import { invoke } from "@tauri-apps/api/core";

/** Centre frequencies of the ten bands (Hz), as in `playback/eq.rs`. */
export const EQ_BANDS = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
export const EQ_MAX_DB = 12;

export interface EqSettings {
  enabled: boolean;
  preampDb: number;
  autoPreamp: boolean;
  gainsDb: number[];
}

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

/** Largest boost: what the automatic preamp takes off. */
export const headroomDb = (s: EqSettings) => (s.autoPreamp ? Math.max(0, ...s.gainsDb) : 0);
