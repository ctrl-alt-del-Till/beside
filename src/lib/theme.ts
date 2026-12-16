/**
 * Appearance: accent color (preset or own), background (dark or OLED black), list density and colors
 * taken from covers. The accent is set as `--accent`/`--on-accent` on <html>; background and density
 * as `data-bg`/`data-density`. The CSS lives in styles.css.
 */
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

export type Preset = "amber" | "pink" | "turquoise";
export type Theme = Preset | "custom";

export const THEMES: { id: Preset; color: string }[] = [
  { id: "amber", color: "#f5a524" },
  { id: "pink", color: "#ff2e88" },
  { id: "turquoise", color: "#3bd6c6" },
];

export interface Appearance {
  theme: Theme;
  /** Own accent color (#rrggbb), used when `theme` is "custom". */
  custom: string;
  background: "dark" | "oled";
  density: "comfortable" | "compact";
  /** Album header gets a color wash from the cover. */
  coverHeader: boolean;
  /** The accent follows the cover of what is playing. */
  coverAccent: boolean;
}

const KEY = "ui.appearance";
const LEGACY_KEY = "ui.theme";
const EVENT = "beside-appearance";
const DEFAULTS: Appearance = {
  theme: "amber",
  custom: "#7c9cff",
  background: "dark",
  density: "comfortable",
  coverHeader: true,
  coverAccent: false,
};

const isHex = (v: unknown): v is string => typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v);

export function loadAppearance(): Appearance {
  let saved: Partial<Appearance> = {};
  try {
    saved = JSON.parse(localStorage.getItem(KEY) ?? "{}") ?? {};
  } catch {
    /* broken entry: defaults */
  }
  const legacy = localStorage.getItem(LEGACY_KEY);
  const a = { ...DEFAULTS, ...(legacy && !localStorage.getItem(KEY) ? { theme: legacy as Theme } : {}), ...saved };
  return {
    theme: a.theme === "custom" || THEMES.some((t) => t.id === a.theme) ? a.theme : DEFAULTS.theme,
    custom: isHex(a.custom) ? a.custom.toLowerCase() : DEFAULTS.custom,
    background: a.background === "oled" ? "oled" : "dark",
    density: a.density === "compact" ? "compact" : "comfortable",
    coverHeader: a.coverHeader !== false,
    coverAccent: a.coverAccent === true,
  };
}

let current = DEFAULTS;
/** Accent taken from the playing cover, if that is switched on and the cover has a usable color. */
let coverAccent: string | null = null;

/** Applies the appearance to the page (no saving). Call before the first render. */
export function applyAppearance(a: Appearance) {
  current = a;
  const root = document.documentElement;
  if (a.background === "oled") root.dataset.bg = "oled";
  else delete root.dataset.bg;
  if (a.density === "compact") root.dataset.density = "compact";
  else delete root.dataset.density;
  if (!a.coverAccent) coverAccent = null;
  setAccent(coverAccent ?? baseAccent(a));
}

/** Saves and applies; open views and the other window follow. */
export function saveAppearance(a: Appearance) {
  localStorage.setItem(KEY, JSON.stringify(a));
  localStorage.removeItem(LEGACY_KEY);
  applyAppearance(a);
  window.dispatchEvent(new CustomEvent(EVENT));
}

// The other window (main or mini player) saved: follow it.
window.addEventListener("storage", (e) => {
  if (e.key !== KEY) return;
  applyAppearance(loadAppearance());
  window.dispatchEvent(new CustomEvent(EVENT));
});

export function useAppearance(): Appearance {
  const [a, setA] = useState(current);
  useEffect(() => {
    const on = () => setA(current);
    window.addEventListener(EVENT, on);
    on();
    return () => window.removeEventListener(EVENT, on);
  }, []);
  return a;
}

const baseAccent = (a: Appearance) => (a.theme === "custom" ? a.custom : THEMES.find((t) => t.id === a.theme)!.color);

function setAccent(hex: string) {
  const root = document.documentElement.style;
  root.setProperty("--accent", hex);
  root.setProperty("--on-accent", onAccent(hex));
}

// ---- colors ---------------------------------------------------------------------------------------

type Rgb = [number, number, number];
const parse = (hex: string): Rgb => {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};
const toHex = (c: Rgb) => `#${c.map((v) => Math.round(Math.min(255, Math.max(0, v))).toString(16).padStart(2, "0")).join("")}`;

function luminance(hex: string): number {
  const lin = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  const [r, g, b] = parse(hex).map(lin);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

const contrast = (a: number, b: number) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);

/** Text color on accent backgrounds: dark or white, whichever is easier to read. */
export function onAccent(hex: string): string {
  const l = luminance(hex);
  return contrast(l, luminance("#111113")) >= contrast(l, 1) ? "#111113" : "#ffffff";
}

/** An own accent this dark gets lost on the dark background. */
export const tooDark = (hex: string) => contrast(luminance(hex), luminance("#111113")) < 3;

function toHsl([r, g, b]: Rgb): Rgb {
  const [rf, gf, bf] = [r / 255, g / 255, b / 255];
  const max = Math.max(rf, gf, bf);
  const min = Math.min(rf, gf, bf);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = d / (1 - Math.abs(2 * l - 1));
  const h = max === rf ? ((gf - bf) / d + 6) % 6 : max === gf ? (bf - rf) / d + 2 : (rf - gf) / d + 4;
  return [h * 60, s, l];
}

function fromHsl([h, s, l]: Rgb): Rgb {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = l - c / 2;
  const [r, g, b] = h < 60 ? [c, x, 0] : h < 120 ? [x, c, 0] : h < 180 ? [0, c, x] : h < 240 ? [0, x, c] : h < 300 ? [x, 0, c] : [c, 0, x];
  return [(r + m) * 255, (g + m) * 255, (b + m) * 255];
}

/** A cover color made usable as accent (bright and saturated enough); null for grey covers. */
export function vivid(hex: string): string | null {
  const [h, s, l] = toHsl(parse(hex));
  if (s < 0.15) return null;
  return toHex(fromHsl([h, Math.max(s, 0.55), Math.min(0.68, Math.max(0.58, l))]));
}

// ---- colors from covers ---------------------------------------------------------------------------

const cache = new Map<string, Promise<string | null>>();

/** Main color of a cached cover (#rrggbb), computed once by the backend. */
export function coverColor(key: string): Promise<string | null> {
  let p = cache.get(key);
  if (!p) {
    p = invoke<string | null>("cover_color", { key }).catch(() => null);
    cache.set(key, p);
  }
  return p;
}

/** Color of a cover for tinting, or null (no cover, not switched on, still loading). */
export function useCoverColor(key: string | null | undefined, enabled: boolean): string | null {
  const [color, setColor] = useState<string | null>(null);
  useEffect(() => {
    setColor(null);
    if (!key || !enabled) return;
    let live = true;
    coverColor(key).then((c) => live && setColor(c));
    return () => {
      live = false;
    };
  }, [key, enabled]);
  return color;
}

/** Lets the accent follow the playing cover while that is switched on. Use once per window. */
export function useCoverAccent(key: string | null | undefined) {
  const a = useAppearance();
  useEffect(() => {
    let live = true;
    // Keep the old accent until the new color is known, so a track change does not flash.
    const apply = (c: string | null) => {
      coverAccent = c ? vivid(c) : null;
      setAccent(coverAccent ?? baseAccent(a));
    };
    if (!a.coverAccent || !key) apply(null);
    else coverColor(key).then((c) => live && apply(c));
    return () => {
      live = false;
    };
  }, [key, a]);
}
