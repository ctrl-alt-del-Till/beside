import { AudioLines } from "lucide-react";
import { useEffect, useRef } from "react";
import { t } from "../i18n";
import { usePersistentState } from "../lib/persist";
import { onSpectrum, setSpectrum } from "../lib/player";

const STYLES = ["led", "bars", "off"] as const;
type Style = (typeof STYLES)[number];

const WIDTH = 144;
const HEIGHT = 36;
const GAP = 2;
const SEGMENTS = 9;
const SEG_GAP = 1.5;
/** Frames older than this count as silence (paused, stopped). */
const STALE_MS = 150;
/** Fall speed of bars and peaks without new frames, full height per second. */
const FALL_PER_S = 2.2;
const PEAK_HOLD_MS = 500;
const PEAK_FALL_PER_S = 0.9;

/** Mixes two #rrggbb colours, `t` = share of `b`. */
function mix(a: string, b: string, t: number): string {
  const pa = parseInt(a.slice(1), 16);
  const pb = parseInt(b.slice(1), 16);
  const ch = (s: number) => Math.round(((pa >> s) & 255) * (1 - t) + ((pb >> s) & 255) * t);
  return `rgb(${ch(16)}, ${ch(8)}, ${ch(0)})`;
}

function colours() {
  const css = getComputedStyle(document.documentElement);
  const accent = css.getPropertyValue("--accent").trim() || "#f5a524";
  const hex = /^#[0-9a-f]{6}$/i.test(accent) ? accent : "#f5a524";
  return { accent: hex, soft: mix(hex, "#ffffff", 0.45), off: css.getPropertyValue("--line").trim() || "#26262b" };
}

/** Spectrum analyser in the player bar. Click switches LED / bars / off. */
export function Spectrum({ playing }: { playing: boolean }) {
  const [style, setStyle] = usePersistentState<Style>("ui.spectrum", "led", STYLES);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const next = STYLES[(STYLES.indexOf(style) + 1) % STYLES.length];
  const names: Record<Style, string> = { led: t.player.spectrumLed, bars: t.player.spectrumBars, off: t.player.spectrumOff };
  const title = t.player.spectrumTitle(names[style], names[next]);

  // Ask the backend for frames only while they are shown.
  useEffect(() => {
    const update = () => setSpectrum(style !== "off" && playing && document.visibilityState === "visible").catch(console.error);
    update();
    document.addEventListener("visibilitychange", update);
    return () => document.removeEventListener("visibilitychange", update);
  }, [style, playing]);
  useEffect(() => () => void setSpectrum(false).catch(console.error), []);

  useEffect(() => {
    if (style === "off") return;
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    const dpr = window.devicePixelRatio || 1;
    canvas.width = WIDTH * dpr;
    canvas.height = HEIGHT * dpr;
    ctx.scale(dpr, dpr);

    let target: number[] = [];
    let lastFrame = 0;
    let shown: number[] = [];
    let peaks: { v: number; at: number }[] = [];
    let raf = 0;
    let last = performance.now();
    let col = colours();
    let colAt = 0;

    const draw = (now: number) => {
      const dt = Math.min(0.1, (now - last) / 1000);
      last = now;
      if (now - colAt > 1000) {
        col = colours();
        colAt = now;
      }
      const stale = now - lastFrame > STALE_MS;
      const n = Math.max(target.length, shown.length, 1);
      const bw = (WIDTH - GAP * (n - 1)) / n;
      ctx.clearRect(0, 0, WIDTH, HEIGHT);
      let active = !stale;
      for (let i = 0; i < n; i++) {
        const want = stale ? 0 : (target[i] ?? 0);
        const v = Math.max(want, (shown[i] ?? 0) - FALL_PER_S * dt);
        shown[i] = v;
        const p = peaks[i] ?? { v: 0, at: 0 };
        if (v >= p.v) peaks[i] = { v, at: now };
        else if (now - p.at > PEAK_HOLD_MS) peaks[i] = { v: Math.max(v, p.v - PEAK_FALL_PER_S * dt), at: p.at };
        if (v > 0.001 || peaks[i].v > 0.001) active = true;
        const x = i * (bw + GAP);
        if (style === "led") {
          const sh = (HEIGHT - SEG_GAP * (SEGMENTS - 1)) / SEGMENTS;
          const lit = Math.round(v * SEGMENTS);
          const peak = Math.min(SEGMENTS - 1, Math.round(peaks[i].v * SEGMENTS) - 1);
          for (let s = 0; s < SEGMENTS; s++) {
            const y = HEIGHT - (s + 1) * sh - s * SEG_GAP;
            ctx.fillStyle = s < lit ? (s >= SEGMENTS - 2 ? col.soft : col.accent) : s === peak ? col.soft : col.off;
            ctx.fillRect(x, y, bw, sh);
          }
        } else {
          const h = Math.max(1, v * HEIGHT);
          ctx.fillStyle = col.accent;
          ctx.beginPath();
          ctx.roundRect(x, HEIGHT - h, bw, h, [Math.min(2, bw / 2), Math.min(2, bw / 2), 0, 0]);
          ctx.fill();
          if (peaks[i].v > 0.02) {
            ctx.fillStyle = col.soft;
            ctx.fillRect(x, HEIGHT - peaks[i].v * HEIGHT - 2, bw, 1.5);
          }
        }
      }
      raf = active ? requestAnimationFrame(draw) : 0;
    };

    const kick = () => {
      if (!raf) {
        last = performance.now();
        raf = requestAnimationFrame(draw);
      }
    };
    const un = onSpectrum((levels) => {
      target = levels.map((l) => l / 255);
      lastFrame = performance.now();
      kick();
    });
    raf = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(raf);
      un.then((f) => f());
    };
  }, [style]);

  return (
    <button className={`spectrum spectrum-${style}`} onClick={() => setStyle(next)} title={title} aria-label={title}>
      {style === "off" ? <AudioLines size={18} /> : <canvas ref={canvasRef} style={{ width: WIDTH, height: HEIGHT }} aria-hidden="true" />}
    </button>
  );
}
