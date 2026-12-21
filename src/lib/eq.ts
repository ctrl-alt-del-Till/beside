import { invoke } from "@tauri-apps/api/core";

/** Centre frequencies of the ten bands (Hz), as in `playback/eq.rs`. */
export const EQ_BANDS = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
export const EQ_MAX_DB = 12;

export type FilterKind = "Peak" | "LowShelf" | "HighShelf";
export interface EqFilter {
  kind: FilterKind;
  freq: number;
  gainDb: number;
  q: number;
}

/** Headphone correction from AutoEq (parametric profile of one measurement). */
export interface Correction {
  enabled: boolean;
  name: string;
  /** Who measured it, e.g. "oratory1990". */
  source: string;
  /** Folder in the AutoEq results, e.g. "oratory1990/over-ear/Sennheiser HD 600". */
  path: string;
  preampDb: number;
  filters: EqFilter[];
}

export interface EqSettings {
  enabled: boolean;
  preampDb: number;
  autoPreamp: boolean;
  gainsDb: number[];
  correction: Correction | null;
}

export interface Measurement {
  source: string;
  rig: string | null;
  path: string;
  /** AutoEq's most accurate measurement of this headphone. */
  recommended: boolean;
}
export interface Headphone {
  name: string;
  /** Recommended first. */
  measurements: Measurement[];
}

/** Headphones in the AutoEq index (downloaded on the first search, then cached). */
export const searchHeadphones = (query: string) => invoke<Headphone[]>("autoeq_search", { query });
/** The parametric profile of one measurement, switched on. */
export const loadCorrection = (name: string, m: Measurement) => invoke<Correction>("autoeq_load", { name, source: m.source, path: m.path });

export interface EqState {
  settings: EqSettings;
  /** Output device the settings are for. */
  device: string | null;
  /** The device has settings of its own (otherwise the general ones apply). */
  perDevice: boolean;
}

export const getEq = () => invoke<EqState>("player_get_eq");
/** Own settings for the current device on/off; returns what applies now. */
export const setEqPerDevice = (on: boolean) => invoke<EqState>("player_set_eq_per_device", { on });
/** `persist` false while a slider is dragged, true when it is let go. */
export const setEq = (settings: EqSettings, persist: boolean) => invoke("player_set_eq", { settings, persist });

export type BuiltinPreset = "flat" | "bass" | "treble" | "vocal" | "loudness" | "electronic" | "acoustic";

export const BUILTIN_PRESETS: Record<BuiltinPreset, number[]> = {
  flat: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  bass: [6, 5, 4, 2, 0, 0, 0, 0, 0, 0],
  treble: [0, 0, 0, 0, 0, 1, 2, 4, 5, 6],
  vocal: [-2, -2, -1, 0, 2, 4, 4, 2, 0, -1],
  loudness: [5, 4, 2, 0, -1, -1, 0, 2, 4, 5],
  electronic: [5, 4, 1, 0, -2, 1, 0, 1, 4, 5],
  acoustic: [3, 3, 2, 1, 1, 1, 2, 3, 2, 1],
};

export interface CustomPreset {
  name: string;
  gains: number[];
}

/** Own presets are a UI matter: stored per device, like the other UI options. */
const STORAGE = "ui.eq.presets";

export function loadCustomPresets(): CustomPreset[] {
  try {
    const list = JSON.parse(localStorage.getItem(STORAGE) ?? "[]");
    return Array.isArray(list) ? list.filter((p) => typeof p?.name === "string" && Array.isArray(p?.gains) && p.gains.length === 10) : [];
  } catch {
    return [];
  }
}

export function saveCustomPresets(list: CustomPreset[]) {
  localStorage.setItem(STORAGE, JSON.stringify(list));
}

export const sameGains = (a: number[], b: number[]) => a.every((v, i) => Math.abs(v - b[i]) < 0.05);

// ---------- Frequency response (same filters as playback/eq.rs, for the curve and the preamp) ----------

const RATE = 48_000;
const BAND_Q = Math.SQRT2;

/** All filters that apply: the bands (if on), then the headphone correction (if on). */
export function activeFilters(s: EqSettings): EqFilter[] {
  const out: EqFilter[] = [];
  if (s.enabled) s.gainsDb.forEach((g, i) => Math.abs(g) >= 0.05 && out.push({ kind: "Peak", freq: EQ_BANDS[i], gainDb: g, q: BAND_Q }));
  if (s.correction?.enabled) out.push(...s.correction.filters);
  return out;
}

function coeffs(f: EqFilter) {
  const a = 10 ** (f.gainDb / 40);
  const w0 = (2 * Math.PI * f.freq) / RATE;
  const cos = Math.cos(w0);
  const alpha = Math.sin(w0) / (2 * f.q);
  const k = 2 * Math.sqrt(a) * alpha;
  let b: number[], d: number[];
  if (f.kind === "Peak") {
    b = [1 + alpha * a, -2 * cos, 1 - alpha * a];
    d = [1 + alpha / a, -2 * cos, 1 - alpha / a];
  } else if (f.kind === "LowShelf") {
    b = [a * (a + 1 - (a - 1) * cos + k), 2 * a * (a - 1 - (a + 1) * cos), a * (a + 1 - (a - 1) * cos - k)];
    d = [a + 1 + (a - 1) * cos + k, -2 * (a - 1 + (a + 1) * cos), a + 1 + (a - 1) * cos - k];
  } else {
    b = [a * (a + 1 + (a - 1) * cos + k), -2 * a * (a - 1 + (a + 1) * cos), a * (a + 1 + (a - 1) * cos - k)];
    d = [a + 1 - (a - 1) * cos + k, 2 * (a - 1 - (a + 1) * cos), a + 1 - (a - 1) * cos - k];
  }
  return { b, d };
}

/** Level of the filters at `freq` in dB. */
export function responseDb(filters: EqFilter[], freq: number): number {
  const w = (2 * Math.PI * freq) / RATE;
  let db = 0;
  for (const f of filters) {
    const { b, d } = coeffs(f);
    const num = (b[0] + b[1] * Math.cos(w) + b[2] * Math.cos(2 * w)) ** 2 + (b[1] * Math.sin(w) + b[2] * Math.sin(2 * w)) ** 2;
    const den = (d[0] + d[1] * Math.cos(w) + d[2] * Math.cos(2 * w)) ** 2 + (d[1] * Math.sin(w) + d[2] * Math.sin(2 * w)) ** 2;
    db += 10 * Math.log10(num / den);
  }
  return db;
}

/** Log-spaced frequencies from 20 Hz to 20 kHz. */
export const curveFreqs = (n: number) => Array.from({ length: n }, (_, i) => 20 * 1000 ** (i / (n - 1)));

/** What the automatic preamp takes off: the highest point of the curve (as playback does). */
export const headroomDb = (s: EqSettings) => {
  if (!s.autoPreamp) return 0;
  const filters = activeFilters(s);
  return filters.length ? Math.max(0, ...curveFreqs(401).map((f) => responseDb(filters, f))) : 0;
};
