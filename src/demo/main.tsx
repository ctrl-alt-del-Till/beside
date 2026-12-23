// README screenshot demo: the real UI with an invented library instead of the Rust backend.
// Open demo.html?shot=albums|album|search|stats|dj|quality|spectrogram|signal|eq|playing|doctor|radio|cover (see scripts/screenshots.sh). Not shipped.

import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { albums, COVER_COLORS, COVERS, details, genreOf, history, LOSSY_SOURCE, NOW, rng, tracks } from "./data";
import type { Period } from "../lib/stats";
import type { TrackRow } from "../lib/views";
import { t } from "../i18n";

// The screenshot to show.
const shot = new URLSearchParams(location.search).get("shot") ?? "albums";

localStorage.setItem("ui.lang", "en");
// `?look={"density":"compact",...}` tries appearance settings; otherwise the defaults.
const look = new URLSearchParams(location.search).get("look");
if (look) localStorage.setItem("ui.appearance", look);
else localStorage.removeItem("ui.appearance");
localStorage.setItem("ui.detail.open", ["dj", "quality", "spectrogram"].includes(shot) ? "1" : "0");
localStorage.setItem("ui.detail.tab", shot === "dj" ? "dj" : "details");
if (shot === "credits") localStorage.setItem("ui.nowPlaying.tab", "details");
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

// ---------- Radio ----------

/** Station logo: a round badge with the station's initials. */
const logoSvg = (text: string, bg: string, fg: string) =>
  `data:image/svg+xml;charset=utf-8,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 300"><circle cx="150" cy="150" r="118" fill="${bg}"/><text x="150" y="172" font-family="Inter, sans-serif" font-size="68" font-weight="800" text-anchor="middle" fill="${fg}">${text}</text></svg>`,
  )}`;
const STATIONS = [
  { name: "Harbour FM", tags: "indie,alternative", codec: "MP3", bitrate: 192, logo: ["HFM", "#0891b2", "#ecfeff"] },
  { name: "Low Tide Radio", tags: "ambient,chillout", codec: "AAC", bitrate: 128, logo: ["LT", "#6366f1", "#e0e7ff"] },
  { name: "Club Meridian", tags: "house,techno", codec: "MP3", bitrate: 320, logo: ["CM", "#f5a524", "#1c1917"] },
  { name: "Jazz After Dark", tags: "jazz,soul", codec: "FLAC", bitrate: 1000, logo: ["JAD", "#7f1d1d", "#fecaca"] },
  { name: "Northern Lights", tags: "folk,singer-songwriter", codec: "OGG", bitrate: 160, logo: ["NL", "#16a34a", "#f0fdf4"] },
].map((s, i) => {
  COVERS.set(`radio${i + 1}`, logoSvg(s.logo[0], s.logo[1], s.logo[2]));
  return { id: i + 1, name: s.name, url: `https://stream.example/${i + 1}`, uuid: `demo-${i + 1}`, homepage: null, country: "DE", tags: s.tags, codec: s.codec, bitrate: s.bitrate, logo: `radio${i + 1}` };
});
const radioHits = (
  [
    ["Deep Current", "techno,deep house", "MP3", 256, true, 812],
    ["Club Meridian", "house,techno", "MP3", 320, true, 640],
    ["Warehouse 9", "techno,minimal", "AAC", 128, true, 455],
    ["Night Shift Techno", "techno,industrial", "MP3", 192, true, 301],
    ["Afterhours Stream", "techno", "AAC+", 64, false, 120],
  ] as const
).map(([name, tags, codec, bitrate, supported, votes], i) => ({
  id: 0, name, url: `https://stream.example/h${i}`, uuid: i === 1 ? "demo-3" : `hit-${i}`, homepage: null, country: "DE", tags, codec, bitrate, logo: null, favicon: null, supported, votes,
}));
const liveStation = { id: -2_000_000_003, title: "Club Meridian", artist: "", album: "", albumId: null, durationMs: 0, format: "MP3", sampleRate: 44_100, bitDepth: null, explicit: false, cover: "radio3", live: true };
const playing = shot === "radio" ? (liveStation as unknown as ReturnType<typeof playable>) : queue[2];

// ---------- Library doctor ----------

const doctorReport = {
  ignored: 2,
  findings: [
    { id: "m1", kind: "mojibake", title: "BjÃ¶rn Ã…kesson", subtitle: "Ã–stersjÃ¶n", albumId: 3, details: [], tracks: [], trackIds: [301, 302, 303, 304, 305, 306, 307, 308, 309], path: "D:\\Music\\Björn Åkesson\\Östersjön\\01 Ã–stersjÃ¶n.mp3" },
    { id: "s1", kind: "splitAlbum", title: "Night Ferries", subtitle: "Glass Harbor", albumId: 2, details: ["Glass Harbor", "Glass Harbour"], tracks: [], trackIds: [201], path: "D:\\Music\\Glass Harbor\\Night Ferries" },
    { id: "c1", kind: "compilation", title: "Summer Sampler 2024", subtitle: "", albumId: 15, details: ["12"], tracks: [], trackIds: [1501], path: "D:\\Music\\Compilations\\Summer Sampler 2024" },
    { id: "y1", kind: "years", title: "Cedar & Smoke", subtitle: "Hollow Pines", albumId: 8, details: ["2015", "2016"], tracks: [], trackIds: [801], path: "D:\\Music\\Hollow Pines\\Cedar & Smoke" },
    { id: "t1", kind: "trackNumbers", title: "Weekend Physics", subtitle: "Sundial Club", albumId: 15, details: ["3", "0"], tracks: [{ trackId: 1502, file: "07 Gravity Well.flac", fixes: [{ field: "trackNumber", old: "", new: "7", fillsEmpty: true }] }], trackIds: [1502], path: "D:\\Music\\Sundial Club\\Weekend Physics" },
    { id: "n1", kind: "noCover", title: "Harbour Lights", subtitle: "The Lanterns", albumId: 12, details: [], tracks: [], trackIds: [1201], path: "D:\\Music\\The Lanterns\\Harbour Lights" },
  ],
};

// ---------- Cover search ----------

const coverCandidates = (
  [
    ["musicbrainz", "a1", "Neon Afternoon", "2020-05-15", "XE", "Digital Media", 11, "demo7"],
    ["discogs", "1201", "Neon Afternoon (Deluxe Edition)", "2021", "Germany", "2×Vinyl, LP, Album", null, "demo11"],
    ["musicbrainz", "b2", "Neon Afternoon", "2020-06-01", "GB", "CD", 11, "demo15"],
    ["discogs", "1202", "Neon Afternoon", "2020", "Europe", "CD, Album", null, "demo4"],
    ["discogs", "1203", "Neon Afternoon (Remixes)", "2022", "UK", "File, FLAC, EP", null, "demo17"],
  ] as const
).map(([source, id, title, date, country, media, trackCount, cover]) => ({
  source, id, title, artist: "Velvet Arcade", date, country, media, trackCount, thumb: COVERS.get(cover)!,
}));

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

const DEMO_LYRICS = ["City lights are fading slow", "Every window holds a glow", "We were running out of time", "Now the morning feels like mine", "", "Hold the line, hold the night", "Carry me into the light"];

function search({ query }: { query: string }) {
  const q = query.trim().toLowerCase();
  const hit = (s: string | null) => !!s && s.toLowerCase().includes(q);
  const trackHits = tracks.filter((t) => hit(t.title) || hit(t.artist) || hit(t.album) || hit(t.genre));
  const albumHits = albums.filter((a) => hit(a.title) || hit(a.artist));
  const artistNames = [...new Set([...albumHits.map((a) => a.artist), ...trackHits.map((t) => t.artist)])].slice(0, 5);
  // Lyrics: the demo song's lines (see get_lyrics), from two words on, like the backend.
  const words = q.split(/\s+/).filter(Boolean);
  const line = words.length >= 2 ? DEMO_LYRICS.find((l) => l.toLowerCase().includes(q)) : undefined;
  return {
    lyrics: line && byId.get(playing.id) ? [{ track: byId.get(playing.id)!, line }] : [],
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
  format: playing.format, sourceRate: playing.sampleRate, sourceBits: playing.bitDepth, dsdPcmRate: null, resampled: true, replayGainDb: -3.4, replayGainMeasured: true,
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
    lines: DEMO_LYRICS.map((text, i) => ({ timeMs: 112_000 + i * 8_000, text })),
  }),
  autoeq_search: () => [
    {
      name: "Sennheiser HD 600",
      measurements: [
        { source: "oratory1990", rig: null, path: "oratory1990/over-ear/Sennheiser HD 600", recommended: true },
        { source: "crinacle", rig: "GRAS 43AG-7", path: "crinacle/GRAS 43AG-7 over-ear/Sennheiser HD 600", recommended: false },
      ],
    },
  ],
  get_track_credits: ({ trackId }: { trackId: number }) =>
    trackId % 3 === 0
      ? { composer: null, credits: [] }
      : { composer: "Mara Velde", credits: [{ role: "lyricist", name: "Jon Aske" }, { role: "producer", name: "Elin Sato" }, { role: "mixer", name: "Kairo Blue" }] },
  player_state: () => ({ status: "playing", track: playing, index: 2, queueLen: queue.length, queueRev: 1, positionMs: 132_000, durationMs: playing.durationMs, volume: 0.8, replayGain: "album", replayGainPreferMeasured: false, error: null, signal, volumeFixed: false }),
  quality_status: () => ({ running: false, missing: 0 }),
  loudness_status: () => ({ running: false, missing: 1240 }),
  cover_color: ({ key }: { key: string }) => COVER_COLORS.get(key) ?? null,
  matching_tracks: matchingTracks,
  quality_spectrogram: spectrogram,
  player_get_eq: () => ({
    settings: {
      enabled: true,
      preampDb: 0,
      autoPreamp: true,
      gainsDb: [2, 1.5, 1, 0, 0, 0, 0, 0, 1, 1.5],
      correction: {
        enabled: true,
        name: "Sennheiser HD 600",
        source: "oratory1990",
        path: "oratory1990/over-ear/Sennheiser HD 600",
        preampDb: -6.3,
        filters: [
          { kind: "LowShelf", freq: 105, gainDb: 6.5, q: 0.7 },
          { kind: "Peak", freq: 125, gainDb: -2.7, q: 0.55 },
          { kind: "Peak", freq: 8445, gainDb: 3.3, q: 1.61 },
          { kind: "Peak", freq: 522, gainDb: 0.7, q: 1.02 },
          { kind: "Peak", freq: 1298, gainDb: -1.2, q: 2.14 },
          { kind: "HighShelf", freq: 10000, gainDb: -3.1, q: 0.7 },
          { kind: "Peak", freq: 3158, gainDb: -1.8, q: 3.67 },
          { kind: "Peak", freq: 2166, gainDb: 0.9, q: 3.32 },
          { kind: "Peak", freq: 6639, gainDb: 2.2, q: 5.82 },
          { kind: "Peak", freq: 5433, gainDb: -1.2, q: 5.7 },
        ],
      },
    },
    device: "FiiO Q3",
    perDevice: true,
  }),
  player_set_eq: () => null,
  player_devices: () => ({ devices: [{ id: "1", name: "Speakers (Topping E30 II)" }, { id: "2", name: "Headphones (Realtek)" }], defaultName: "Speakers (Topping E30 II)", selected: null }),
  player_queue: () => queue,
  radio_list: () => STATIONS,
  radio_search: () => radioHits,
  radio_now_title: () => "Kairo Blue – Midnight Transit",
  doctor_count: () => doctorReport.findings.length - 1,
  doctor_examine: () => doctorReport,
  tag_history: () => ({ batches: [], backupBytes: 412_000_000, keepDays: 30, maxGb: 2 }),
  // A beta version for the beta shot, so its "stays on the beta" note shows when switched off.
  "plugin:app|version": () => (shot === "beta" ? "1.1.0-2" : "1.0.0"),
  db_backups: () => [
    { path: "a", kind: "auto", version: 24, created: Date.now() - 2 * 86_400_000, bytes: 48_000_000 },
    { path: "b", kind: "update", version: 23, created: Date.now() - 6 * 86_400_000, bytes: 47_000_000 },
  ],
  cover_search: () => ({ artist: "Velvet Arcade", album: "Neon Afternoon", candidates: coverCandidates, discogs: true, warnings: [] }),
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
const { applyAppearance, loadAppearance } = await import("../lib/theme");
applyAppearance(loadAppearance());

const albumOf: Record<string, number> = { album: 1, credits: 1, playing: 1, dj: 1, signal: 1, eq: 1, quality: 9, spectrogram: 9 };
const props: Parameters<typeof App>[0] =
  albumOf[shot]
    ? { initialRoute: { view: "album" as const, albumId: albumOf[shot] } }
    : shot === "search"
      ? { initialQuery: "night" }
      : shot === "lyricsearch"
        ? { initialQuery: "hold the line" }
      : shot === "stats"
        ? { initialRoute: { view: "stats" as const } }
        : shot === "doctor" || shot === "radio"
          ? { initialRoute: { view: shot } }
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
if (shot === "radio") (await waitFor(".radio-tag:nth-child(4)")).click();
if (shot === "credits") (await waitFor(".cover-btn")).click();
if (shot === "settings") (await waitFor(".topbar .icon-btn:last-child")).click();
if (shot === "about" || shot === "beta") {
  (await waitFor(".topbar .icon-btn:last-child")).click();
  await waitFor(".settings-dialog .settings-section");
  [...document.querySelectorAll<HTMLButtonElement>(".settings-dialog .btn")].find((b) => b.textContent === t.about.open)?.click();
  if (shot === "beta") (await waitFor('.about-dialog input[type="checkbox"]:not(:checked)')).click();
}
if (shot === "cover") {
  // The dialog as opened from an album without a cover (album 99 does not exist, so no current cover).
  const { CoverSearchDialog } = await import("../components/CoverSearchDialog");
  const host = document.body.appendChild(document.createElement("div"));
  const rows = details.get(7)!.tracks.map((t) => ({ ...t, albumId: 99 }));
  ReactDOM.createRoot(host).render(<CoverSearchDialog tracks={rows} onCancel={() => {}} onDone={() => {}} />);
  (await waitFor(".cover-candidate:nth-child(2)")).click();
}
