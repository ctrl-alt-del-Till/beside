// Invented demo library for the README screenshots (demo.html). All artists, albums and titles
// are made up; covers are generated SVG patterns. Not part of the app bundle.

import type { AlbumSummary } from "../lib/library";
import type { AlbumDetail, TrackRow } from "../lib/views";

/** Small deterministic PRNG, so every screenshot run shows the same data. */
export function rng(seed: number) {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let x = s;
    x = Math.imul(x ^ (x >>> 15), x | 1);
    x ^= x + Math.imul(x ^ (x >>> 7), x | 61);
    return ((x ^ (x >>> 14)) >>> 0) / 4294967296;
  };
}

interface AlbumSeed {
  artist: string;
  title: string;
  year: number;
  genre: string;
  format: "FLAC" | "MP3" | "ALAC" | "AAC";
  colors: [string, string, string];
  shape: "circle" | "stripes" | "grid" | "wave" | "sun" | "blocks";
  tracks?: string[];
}

const ALBUMS: AlbumSeed[] = [
  { artist: "Mara Velde", title: "Low Sun Atlas", year: 2021, genre: "Electronic", format: "FLAC", colors: ["#f5a524", "#7c2d12", "#1c1917"], shape: "sun",
    tracks: ["Northbound", "Salt Flats", "Low Sun Atlas", "Glass Weather", "Paper Lanterns", "The Long Exposure", "Driftwood Signal", "Amber Hour", "Kites Over Tarifa", "Last Light Ferry"] },
  { artist: "Glass Harbor", title: "Night Ferries", year: 2019, genre: "Indie", format: "FLAC", colors: ["#1e3a8a", "#38bdf8", "#0f172a"], shape: "wave" },
  { artist: "The Quiet Engines", title: "Paper Satellites", year: 2016, genre: "Post-Rock", format: "FLAC", colors: ["#e5e7eb", "#6b7280", "#111827"], shape: "circle" },
  { artist: "Juno Okafor", title: "Copper Season", year: 2023, genre: "Soul", format: "ALAC", colors: ["#b45309", "#fde68a", "#451a03"], shape: "stripes" },
  { artist: "Northline Collective", title: "Signal / Noise", year: 2018, genre: "Jazz", format: "FLAC", colors: ["#0d9488", "#ccfbf1", "#042f2e"], shape: "grid" },
  { artist: "Elin Sato", title: "Tidal Rooms", year: 2022, genre: "Ambient", format: "FLAC", colors: ["#6366f1", "#c7d2fe", "#1e1b4b"], shape: "wave" },
  { artist: "Velvet Arcade", title: "Neon Afternoon", year: 2020, genre: "Synth-pop", format: "MP3", colors: ["#ff2e88", "#3bd6c6", "#1a1033"], shape: "blocks" },
  { artist: "Hollow Pines", title: "Cedar & Smoke", year: 2015, genre: "Folk", format: "FLAC", colors: ["#3f6212", "#d9f99d", "#1a2e05"], shape: "stripes" },
  { artist: "Kairo Blue", title: "Midnight Transit", year: 2024, genre: "House", format: "FLAC", colors: ["#2563eb", "#f472b6", "#0b1026"], shape: "circle" },
  { artist: "Ada Lindqvist", title: "Small Hours", year: 2017, genre: "Jazz", format: "ALAC", colors: ["#7f1d1d", "#fca5a5", "#1f0a0a"], shape: "sun" },
  { artist: "Static Bloom", title: "Frequency Garden", year: 2021, genre: "Electronic", format: "MP3", colors: ["#16a34a", "#fef08a", "#052e16"], shape: "grid" },
  { artist: "The Lanterns", title: "Harbour Lights", year: 2014, genre: "Rock", format: "MP3", colors: ["#ea580c", "#fed7aa", "#2a1306"], shape: "blocks" },
  { artist: "Mira Chen", title: "Afterimage", year: 2025, genre: "Electronic", format: "FLAC", colors: ["#a855f7", "#f5d0fe", "#180826"], shape: "circle" },
  { artist: "Boreal", title: "White Noise Forest", year: 2019, genre: "Ambient", format: "FLAC", colors: ["#94a3b8", "#f8fafc", "#0f172a"], shape: "stripes" },
  { artist: "Sundial Club", title: "Weekend Physics", year: 2022, genre: "House", format: "AAC", colors: ["#facc15", "#f97316", "#1c1203"], shape: "sun" },
  { artist: "Orla Finch", title: "Postcards from Nowhere", year: 2018, genre: "Folk", format: "FLAC", colors: ["#be123c", "#fecdd3", "#2a0610"], shape: "wave" },
  { artist: "Basalt", title: "Deep Shelf", year: 2023, genre: "Techno", format: "FLAC", colors: ["#525252", "#f5a524", "#0a0a0a"], shape: "grid" },
  { artist: "Copper & Coast", title: "Long Way Round", year: 2020, genre: "Indie", format: "MP3", colors: ["#0891b2", "#fde047", "#082f49"], shape: "blocks" },
];

const WORDS_A = ["Night", "Paper", "Silver", "Hollow", "Quiet", "Electric", "Golden", "Distant", "Velvet", "Winter", "Open", "Northern", "Slow", "Bright", "Lost", "Midnight"];
const WORDS_B = ["Rooms", "Rivers", "Signals", "Engines", "Gardens", "Harbours", "Letters", "Highways", "Shadows", "Satellites", "Mornings", "Echoes", "Fields", "Lights", "Ferries", "Tides"];

const KEYS = ["8A", "9A", "10A", "11B", "5A", "7B", "2A", "4B", "12A", "6A"];
const KEY_NAMES: Record<string, string> = { "8A": "Am", "9A": "Em", "10A": "Bm", "11B": "A", "5A": "Cm", "7B": "F", "2A": "Ebm", "4B": "Ab", "12A": "Dbm", "6A": "Gm" };

const COMMENTS: Record<number, string> = {
  1: "Perfect opener, slow build into the first drop around 2:10.",
  3: "Title track. Warm pads, the bassline carries the whole set; works great after sunset.",
  4: "Remastered 2023",
  6: "Long one — let it run. Lovely field recordings from the Lisbon ferry at the very end.",
  9: "DJ; peak time; dance floor;",
};

/** Typical DR values per genre (loud club music low, jazz and ambient high). */
const DR_BY_GENRE: Record<string, number> = {
  Electronic: 9, Indie: 9, "Post-Rock": 11, Soul: 11, Jazz: 14, Ambient: 14, "Synth-pop": 7, Folk: 13, House: 6, Rock: 8, Techno: 6,
};
/** Typical danceability per genre (0–100). */
const DANCE_BY_GENRE: Record<string, number> = {
  Electronic: 62, Indie: 40, "Post-Rock": 22, Soul: 45, Jazz: 25, Ambient: 15, "Synth-pop": 66, Folk: 18, House: 78, Rock: 38, Techno: 74,
};
/** Tracks of "Midnight Transit" that look converted from MP3 (for the quality screenshots). */
export const LOSSY_SOURCE = new Set([903, 906]);

const DAY = 86_400;
export const NOW = Math.floor(Date.now() / 1000);

function coverSvg(a: AlbumSeed, index: number): string {
  const [c1, c2, bg] = a.colors;
  const r = rng(index * 97 + 13);
  let art = "";
  switch (a.shape) {
    case "sun":
      art = `<circle cx="300" cy="340" r="170" fill="${c1}"/>` +
        Array.from({ length: 7 }, (_, i) => `<rect x="0" y="${380 + i * 34}" width="600" height="${10 + i * 2}" fill="${bg}"/>`).join("");
      break;
    case "circle":
      art = Array.from({ length: 6 }, (_, i) => `<circle cx="${300 + (r() - 0.5) * 80}" cy="${300 + (r() - 0.5) * 80}" r="${250 - i * 38}" fill="none" stroke="${i % 2 ? c2 : c1}" stroke-width="${6 + i * 3}" opacity="${0.9 - i * 0.1}"/>`).join("");
      break;
    case "stripes":
      art = Array.from({ length: 12 }, (_, i) => `<rect x="${i * 50}" y="0" width="${18 + r() * 24}" height="600" fill="${i % 3 ? c1 : c2}" opacity="${0.35 + r() * 0.6}"/>`).join("");
      break;
    case "grid":
      art = Array.from({ length: 36 }, (_, i) => {
        const x = (i % 6) * 100 + 10;
        const y = Math.floor(i / 6) * 100 + 10;
        return `<rect x="${x}" y="${y}" width="80" height="80" rx="${r() > 0.6 ? 40 : 6}" fill="${r() > 0.5 ? c1 : c2}" opacity="${0.2 + r() * 0.8}"/>`;
      }).join("");
      break;
    case "wave":
      art = Array.from({ length: 9 }, (_, i) => {
        const y = 120 + i * 50;
        const amp = 20 + r() * 50;
        return `<path d="M0 ${y} C 150 ${y - amp}, 300 ${y + amp}, 600 ${y - amp / 2}" fill="none" stroke="${i % 2 ? c1 : c2}" stroke-width="${4 + r() * 10}" opacity="0.85"/>`;
      }).join("");
      break;
    case "blocks":
      art = Array.from({ length: 9 }, () => `<rect x="${r() * 420}" y="${r() * 420}" width="${80 + r() * 200}" height="${80 + r() * 200}" fill="${r() > 0.5 ? c1 : c2}" opacity="${0.5 + r() * 0.5}" transform="rotate(${(r() - 0.5) * 30} 300 300)"/>`).join("");
      break;
  }
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 600"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${bg}"/><stop offset="1" stop-color="${c1}" stop-opacity="0.35"/></linearGradient></defs><rect width="600" height="600" fill="${bg}"/><rect width="600" height="600" fill="url(#g)"/>${art}</svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

/** Cover key → data URI (the app asks for `${key}_${size}.jpg`). */
export const COVERS = new Map<string, string>();
/** Cover key → main colour (what the backend's `cover_color` would find). */
export const COVER_COLORS = new Map<string, string>();

export const albums: AlbumSummary[] = [];
export const tracks: TrackRow[] = [];
export const details = new Map<number, AlbumDetail>();

ALBUMS.forEach((a, i) => {
  const id = i + 1;
  const key = `demo${id}`;
  COVERS.set(key, coverSvg(a, i));
  COVER_COLORS.set(key, a.colors[0]);
  const r = rng(id * 31);
  const titles =
    a.tracks ?? Array.from({ length: 8 + Math.floor(r() * 5) }, () => `${WORDS_A[Math.floor(r() * WORDS_A.length)]} ${WORDS_B[Math.floor(r() * WORDS_B.length)]}`);
  const lossless = a.format === "FLAC" || a.format === "ALAC";
  const hiRes = id === 1 || id === 13;
  const albumTracks: TrackRow[] = titles.map((title, n) => {
    const key = KEYS[Math.floor(r() * KEYS.length)];
    const durationMs = Math.round((170 + r() * 260) * 1000);
    const featured = id === 1;
    const rating = featured ? [5, 4, 5, 4, 0, 5, 3, 4, 0, 4][n] ?? 0 : r() > 0.45 ? 2 + Math.floor(r() * 4) : 0;
    const plays = Math.floor(r() * (featured ? 60 : 25));
    return {
      id: id * 100 + n + 1,
      discNo: 1,
      trackNo: n + 1,
      title,
      artist: a.artist,
      album: a.title,
      albumId: id,
      year: a.year,
      genre: featured && n === 3 ? "Downtempo" : a.genre,
      durationMs,
      rating,
      comment: featured ? COMMENTS[n + 1] ?? null : null,
      format: a.format,
      bitrate: lossless ? Math.round(hiRes ? 2400 + r() * 900 : 780 + r() * 300) : a.format === "AAC" ? 256 : 320,
      sampleRate: hiRes ? 96000 : 44100,
      bitDepth: lossless ? (hiRes ? 24 : 16) : null,
      bpm: Math.round(90 + r() * 40),
      musicalKey: KEY_NAMES[key],
      camelot: key,
      playCount: plays,
      path: `D:\\Music\\${a.artist}\\${a.title}\\${String(n + 1).padStart(2, "0")} ${title}.${a.format === "MP3" ? "mp3" : a.format === "FLAC" ? "flac" : "m4a"}`,
      albumArtist: a.artist,
      lastPlayed: plays ? NOW - Math.floor(r() * 60) * DAY : null,
      addedAt: NOW - Math.floor((2026 - Math.min(a.year, 2026)) * 40 + r() * 300) * DAY,
      explicit: false,
      // Deterministic (no extra random numbers, so the other screenshots stay as they were).
      dr: Math.max(4, (DR_BY_GENRE[a.genre] ?? 9) + ((id * 7 + n * 3) % 4) - 1),
      qualityVerdict: !lossless ? "na" : LOSSY_SOURCE.has(id * 100 + n + 1) ? "lossy" : "ok",
      danceability: DANCE_BY_GENRE[a.genre] !== undefined ? Math.min(100, DANCE_BY_GENRE[a.genre] + ((id * 11 + n * 7) % 21) - 10) : null,
      danceabilityManual: false,
      skipCount: 0,
      qualityCutoff: !lossless ? (a.format === "MP3" ? 19_500 : 20_000) : LOSSY_SOURCE.has(id * 100 + n + 1) ? 16_000 : null,
    };
  });
  tracks.push(...albumTracks);
  albums.push({ id, title: a.title, artist: a.artist, year: a.year, trackCount: albumTracks.length, cover: key });
  const rated = albumTracks.filter((t) => t.rating > 0);
  const average = rated.length ? rated.reduce((s, t) => s + t.rating, 0) / rated.length : null;
  details.set(id, {
    id,
    title: a.title,
    artist: a.artist,
    year: a.year,
    cover: key,
    durationMs: albumTracks.reduce((s, t) => s + t.durationMs, 0),
    rating: { average, stars: average === null ? 0 : Math.round(average * 2) / 2, rated: rated.length, total: albumTracks.length },
    tracks: albumTracks,
  });
});

export const genreOf = (albumId: number) => ALBUMS[albumId - 1]?.genre ?? "";

/** About 1,400 plays over the last year, with evenings and weekends busier, for the statistics. */
export const history: { trackId: number; at: number }[] = (() => {
  const r = rng(4242);
  const out: { trackId: number; at: number }[] = [];
  const favourites = [1, 9, 13, 2, 6, 17];
  for (let d = 365; d >= 0; d--) {
    const day = new Date((NOW - d * DAY) * 1000);
    const weekend = day.getDay() === 0 || day.getDay() === 6;
    const n = Math.floor(r() * (weekend ? 9 : 5) + (d < 40 ? 2 : 0));
    for (let i = 0; i < n; i++) {
      const hour = r() < 0.6 ? 18 + Math.floor(r() * 5) : 8 + Math.floor(r() * 10);
      const albumId = r() < 0.55 ? favourites[Math.floor(r() * favourites.length)] : 1 + Math.floor(r() * ALBUMS.length);
      const list = details.get(albumId)!.tracks;
      const t = list[Math.floor(r() * list.length)];
      const at = new Date(day);
      at.setHours(hour, Math.floor(r() * 60), 0, 0);
      out.push({ trackId: t.id, at: Math.floor(at.getTime() / 1000) });
    }
  }
  return out.filter((p) => p.at <= NOW);
})();
