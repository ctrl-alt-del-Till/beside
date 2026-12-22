import { locale, t } from "../i18n";
import { invoke } from "@tauri-apps/api/core";

export interface TrackRow {
  id: number;
  /** Set in playlists: the entry's own id (a track can be in a playlist twice). */
  itemId?: number;
  discNo: number | null;
  trackNo: number | null;
  title: string;
  artist: string;
  album: string;
  albumId: number | null;
  year: number | null;
  genre: string | null;
  durationMs: number;
  rating: number;
  comment: string | null;
  format: string;
  bitrate: number | null;
  sampleRate: number | null;
  bitDepth: number | null;
  bpm: number | null;
  musicalKey: string | null;
  camelot: string | null;
  playCount: number;
  path: string;
  albumArtist: string;
  lastPlayed: number | null;
  addedAt: number;
  explicit: boolean;
  /** After the quality check (see `lib/quality.ts`). */
  dr: number | null;
  qualityVerdict: string | null;
  qualityCutoff: number | null;
  /** 0–100, estimated by the audio analysis (`lib/analysis.ts`) or set by hand. */
  danceability: number | null;
  /** Set by hand: the analysis leaves it alone. */
  danceabilityManual: boolean;
  /** Times skipped with "Next" before the play counted. */
  skipCount: number;
}

export interface AlbumRating {
  average: number | null;
  stars: number;
  rated: number;
  total: number;
}

export interface AlbumDetail {
  id: number;
  title: string;
  artist: string;
  year: number | null;
  cover: string | null;
  durationMs: number;
  rating: AlbumRating;
  tracks: TrackRow[];
}

export interface RatingChange {
  rating: number;
  albumId: number | null;
  albumRating: AlbumRating | null;
}

/** Sent on `window` after every rating, so every view showing the track (lists, player bar) follows. */
export const RATED_EVENT = "beside:rated";
export type RatedDetail = RatingChange & { trackId: number };

export function onRated(handler: (d: RatedDetail) => void): () => void {
  const listener = (e: Event) => handler((e as CustomEvent<RatedDetail>).detail);
  window.addEventListener(RATED_EVENT, listener);
  return () => window.removeEventListener(RATED_EVENT, listener);
}

export const getAlbum = (albumId: number) => invoke<AlbumDetail | null>("get_album", { albumId });
/** null: not in the library (e.g. a file opened from the file manager). */
export const getTrack = (trackId: number) => invoke<TrackRow | null>("get_track", { trackId });

/** Roles besides the composer, as read from the tags (`tags::CREDIT_ROLES`). */
export type CreditRole = "lyricist" | "writer" | "arranger" | "conductor" | "performer" | "producer" | "remixer" | "djmixer" | "mixer" | "engineer";
export interface TrackCredits {
  composer: string | null;
  credits: { role: CreditRole; name: string }[];
}
export const getTrackCredits = (trackId: number) => invoke<TrackCredits>("get_track_credits", { trackId });
export async function rateTrack(trackId: number, stars: number): Promise<RatingChange> {
  const change = await invoke<RatingChange>("rate_track", { trackId, stars });
  window.dispatchEvent(new CustomEvent<RatedDetail>(RATED_EVENT, { detail: { ...change, trackId } }));
  return change;
}
export const setTrackComment = (trackId: number, comment: string) =>
  invoke<string | null>("set_track_comment", { trackId, comment });

/** null: back to the estimate of the analysis. */
export const setTrackDanceability = (trackId: number, value: number | null) =>
  invoke<{ danceability: number | null; manual: boolean }>("set_track_danceability", { trackId, value });

const LOSSLESS = new Set(["FLAC", "ALAC", "WAV", "DSF", "DFF"]);
export const isDsd = (format: string) => format === "DSF" || format === "DFF";
/** "DSD64", "DSD128" … from the DSD sample rate. */
export const dsdLabel = (rate: number | null) => `DSD${rate ? Math.round(rate / 44100) : ""}`;
export const isLossless = (format: string) => LOSSLESS.has(format);

/** Hi-Res: lossless with more than CD quality (24 bit or above 48 kHz). */
export const isHiRes = (t: { format: string; bitDepth: number | null; sampleRate: number | null }) =>
  isLossless(t.format) && ((t.bitDepth ?? 0) >= 24 || (t.sampleRate ?? 0) > 48000);

const nf = new Intl.NumberFormat(locale);
const khz = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });

/** e.g. "912 kbps · 44,1 kHz" (format shown separately as badge). */
export function qualityText(t: Pick<TrackRow, "bitrate" | "sampleRate"> & { format?: string }): string {
  const parts: string[] = [];
  if (t.format && isDsd(t.format)) {
    // "DSD64 · 2.8 MHz": kbps and kHz say little for a 1-bit stream.
    parts.push(dsdLabel(t.sampleRate));
    if (t.sampleRate) parts.push(`${khz.format(t.sampleRate / 1_000_000)} MHz`);
    return parts.join(" · ");
  }
  if (t.bitrate) parts.push(`${nf.format(t.bitrate)} kbps`);
  if (t.sampleRate) parts.push(`${khz.format(t.sampleRate / 1000)} kHz`);
  return parts.join(" · ");
}

/** "52 Min" or "1 Std. 12 Min" for album lengths. */
export function formatLongDuration(ms: number): string {
  const min = Math.round(ms / 60000);
  if (min < 60) return t.time.minutes(min);
  return t.time.hoursMinutes(Math.floor(min / 60), min % 60);
}

export function formatRating(avg: number): string {
  return avg.toLocaleString(locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
}

export interface ArtistSummary {
  name: string;
  albumCount: number;
  trackCount: number;
  cover: string | null;
}

export type ReleaseKind = "album" | "ep" | "single" | "live" | "compilation";

export interface ArtistDetail {
  name: string;
  albums: import("./library").AlbumSummary[];
  /** The artist's albums by release type, only types that occur. */
  releases: { kind: ReleaseKind; albums: import("./library").AlbumSummary[] }[];
  /** Other artists' albums with tracks by this artist. */
  appearsOn: import("./library").AlbumSummary[];
  tracks: TrackRow[];
}

export interface GenreSummary {
  name: string;
  trackCount: number;
  albumCount: number;
}

export interface FolderEntry {
  name: string;
  path: string;
  trackCount: number;
}

export interface FolderListing {
  path: string | null;
  parent: string | null;
  folders: FolderEntry[];
  crumbs: FolderEntry[];
  tracks: TrackRow[];
}

export const listAllTracks = () => invoke<TrackRow[]>("list_all_tracks");
export const getArtists = () => invoke<ArtistSummary[]>("get_artists");
export const getArtist = (name: string) => invoke<ArtistDetail>("get_artist", { name });
export const getGenres = () => invoke<GenreSummary[]>("get_genres");
export const getGenreTracks = (name: string) => invoke<TrackRow[]>("get_genre_tracks", { name });
export const getFolder = (path: string | null) => invoke<FolderListing>("get_folder", { path });

export interface EditResult {
  written: number;
  failed: string[];
}

export interface TagChanges {
  title?: string;
  artist?: string;
  albumArtist?: string;
  album?: string;
  genre?: string;
  year?: string;
  trackNo?: string;
  discNo?: string;
  bpm?: string;
  musicalKey?: string;
  comment?: string;
  label?: string;
  catalogNumber?: string;
  country?: string;
}

export const editTags = (trackIds: number[], changes: TagChanges, coverPath: string | null, removeCover: boolean) =>
  invoke<EditResult>("edit_tags", { trackIds, changes, coverPath, removeCover });
/** Context menu label for showing a file in the system file manager. */
export const revealTracks = (trackIds: number[]) => invoke("reveal_tracks", { trackIds });
export const imagePreview = (path: string) => invoke<ArrayBuffer>("image_preview", { path });
export const appSettingGet = (key: string) => invoke<string | null>("app_setting_get", { key });
export const appSettingSet = (key: string, value: string) => invoke("app_setting_set", { key, value });

const dateFmt = new Intl.DateTimeFormat(locale, { day: "2-digit", month: "2-digit", year: "numeric" });

/** "heute", "gestern", "vor 5 Tagen" or a date, from unix seconds. */
export function formatWhen(unix: number | null): string {
  if (!unix) return "";
  const days = Math.floor((Date.now() / 1000 - unix) / 86400);
  if (days <= 0) return t.time.today;
  if (days === 1) return t.time.yesterday;
  if (days < 30) return t.time.daysAgo(days);
  return dateFmt.format(new Date(unix * 1000));
}
