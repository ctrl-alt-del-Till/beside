import { t } from "../i18n";
import { X } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { useApp } from "../lib/app";
import { errorText } from "../lib/errors";
import {
  BUILTIN_PRESETS,
  EQ_BANDS,
  EQ_MAX_DB,
  getEq,
  headroomDb,
  loadCustomPresets,
  sameGains,
  saveCustomPresets,
  setEq,
  setEqPerDevice,
  type BuiltinPreset,
  type CustomPreset,
  type EqSettings,
  type EqState,
} from "../lib/eq";

const BAND_LABELS = EQ_BANDS.map((f) => (f >= 1000 ? `${f / 1000}k` : String(f)));
const dbText = (v: number) => `${v > 0 ? "+" : v < 0 ? "−" : "±"}${Math.abs(v).toFixed(Math.abs(v) % 1 ? 1 : 0)}`;

/** 10-band equalizer; changes are heard at once and saved when a slider is let go. */
export function EqualizerDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const ref = useRef<HTMLDialogElement>(null);
  const [eq, setLocal] = useState<EqSettings | null>(null);
  const [custom, setCustom] = useState<CustomPreset[]>(loadCustomPresets);
  /** Name being typed for a new preset; null while not saving. */
  const [naming, setNaming] = useState<string | null>(null);
  /** Newest settings, for committing after a drag (the closure may be a render behind). */
  const latest = useRef<EqSettings | null>(null);
  /** Device the settings are for, and whether it has its own. */
  const [device, setDevice] = useState<{ name: string | null; own: boolean }>({ name: null, own: false });

  const load = (s: EqState) => {
    latest.current = s.settings;
    setLocal(s.settings);
    setDevice({ name: s.device, own: s.perDevice });
  };

  useEffect(() => {
    ref.current?.showModal();
    getEq().then(load, (e) => app.toast(errorText(e)));
  }, []);

  const apply = (next: EqSettings, persist: boolean) => {
    latest.current = next;
    setLocal(next);
    setEq(next, persist).catch((e) => app.toast(errorText(e)));
  };
  const commit = () => latest.current && apply(latest.current, true);

  const builtin = (Object.keys(BUILTIN_PRESETS) as BuiltinPreset[]).find((k) => eq && sameGains(eq.gainsDb, BUILTIN_PRESETS[k]));
  const own = custom.find((p) => eq && sameGains(eq.gainsDb, p.gains));
  const presetValue = builtin ? `b:${builtin}` : own ? `c:${own.name}` : "";

  const choosePreset = (value: string) => {
    if (!eq) return;
    const gains = value.startsWith("b:") ? BUILTIN_PRESETS[value.slice(2) as BuiltinPreset] : custom.find((p) => `c:${p.name}` === value)?.gains;
    // Choosing a preset switches the equalizer on: that is what one expects to hear.
    if (gains) apply({ ...eq, enabled: true, gainsDb: [...gains] }, true);
  };

  const savePreset = (name: string) => {
    setNaming(null);
    const trimmed = name.trim();
    if (!eq || !trimmed) return;
    const next = [...custom.filter((p) => p.name !== trimmed), { name: trimmed, gains: [...eq.gainsDb] }];
    setCustom(next);
    saveCustomPresets(next);
  };

  const deletePreset = () => {
    if (!own) return;
    const next = custom.filter((p) => p.name !== own.name);
    setCustom(next);
    saveCustomPresets(next);
  };

  const setGain = (i: number, v: number) => eq && apply({ ...eq, gainsDb: eq.gainsDb.map((g, k) => (k === i ? v : g)) }, false);

  return (
    <dialog ref={ref} className="dialog eq-dialog" onClose={onClose} onClick={(e) => e.target === ref.current && onClose()}>
      <div className="dialog-header">
        <h2>{t.eq.title}</h2>
        <label className="eq-switch">
          <input type="checkbox" checked={eq?.enabled ?? false} disabled={!eq} onChange={(e) => eq && apply({ ...eq, enabled: e.target.checked }, true)} />
          {t.eq.enabled}
        </label>
        <button className="icon-btn" onClick={onClose} aria-label={t.common.close}>
          <X size={18} />
        </button>
      </div>

      {eq && (
        <section className={`settings-section eq-body${eq.enabled ? "" : " off"}`}>
          {naming !== null ? (
            <form
              className="eq-presets"
              onSubmit={(e) => {
                e.preventDefault();
                savePreset(naming);
              }}
            >
              <input
                autoFocus
                className="picker-input"
                value={naming}
                placeholder={t.eq.presetName}
                aria-label={t.eq.presetName}
                onChange={(e) => setNaming(e.target.value)}
                onKeyDown={(e) => {
                  // Escape cancels the name, not the whole dialog.
                  if (e.key === "Escape") {
                    e.preventDefault();
                    setNaming(null);
                  }
                }}
              />
              <button type="submit" className="btn primary" disabled={!naming.trim()}>
                {t.eq.save}
              </button>
              <button type="button" className="btn" onClick={() => setNaming(null)}>
                {t.common.cancel}
              </button>
            </form>
          ) : (
          <div className="eq-presets">
            <select className="picker-input" value={presetValue} onChange={(e) => choosePreset(e.target.value)} aria-label={t.eq.preset}>
              {!presetValue && <option value="">{t.eq.customSetting}</option>}
              <optgroup label={t.eq.builtin}>
                {(Object.keys(BUILTIN_PRESETS) as BuiltinPreset[]).map((k) => (
                  <option key={k} value={`b:${k}`}>
                    {t.eq.presets[k]}
                  </option>
                ))}
              </optgroup>
              {custom.length > 0 && (
                <optgroup label={t.eq.own}>
                  {custom.map((p) => (
                    <option key={p.name} value={`c:${p.name}`}>
                      {p.name}
                    </option>
                  ))}
                </optgroup>
              )}
            </select>
            <button className="btn" onClick={() => setNaming(own?.name ?? "")}>
              {t.eq.savePreset}
            </button>
            {own && (
              <button className="btn" onClick={deletePreset}>
                {t.eq.deletePreset}
              </button>
            )}
          </div>
          )}

          <EqCurve gains={eq.gainsDb} />

          <div className="eq-sliders">
            <EqSlider
              label={t.eq.preamp}
              value={eq.preampDb}
              onInput={(v) => apply({ ...eq, preampDb: v }, false)}
              onCommit={commit}
              className="preamp"
            />
            <div className="eq-divider" />
            {eq.gainsDb.map((g, i) => (
              <EqSlider key={EQ_BANDS[i]} label={BAND_LABELS[i]} unit="Hz" value={g} onInput={(v) => setGain(i, v)} onCommit={commit} />
            ))}
          </div>

          <label className="setting-row check eq-auto">
            <span>
              {t.eq.autoPreamp}
              <small>{eq.autoPreamp && headroomDb(eq) > 0 ? t.eq.autoPreampActive(dbText(-headroomDb(eq))) : t.eq.autoPreampHint}</small>
            </span>
            <input type="checkbox" checked={eq.autoPreamp} onChange={(e) => apply({ ...eq, autoPreamp: e.target.checked }, true)} />
          </label>
          {device.name && (
            <label className="setting-row check eq-auto">
              <span>
                {t.eq.perDevice}
                <small>{device.own ? t.eq.perDeviceOn(device.name) : t.eq.perDeviceOff(device.name)}</small>
              </span>
              <input
                type="checkbox"
                checked={device.own}
                onChange={(e) => setEqPerDevice(e.target.checked).then(load, (err) => app.toast(errorText(err)))}
              />
            </label>
          )}
          <div className="eq-footer">
            <button className="btn" onClick={() => apply({ ...eq, preampDb: 0, gainsDb: [...BUILTIN_PRESETS.flat] }, true)}>
              {t.eq.reset}
            </button>
          </div>
        </section>
      )}

    </dialog>
  );
}

/** Vertical slider from −12 to +12 dB; the fill starts at 0 dB. Double-click resets to 0. */
function EqSlider({ label, unit, value, onInput, onCommit, className }: { label: string; unit?: string; value: number; onInput: (v: number) => void; onCommit: () => void; className?: string }) {
  const pct = ((value + EQ_MAX_DB) / (2 * EQ_MAX_DB)) * 100;
  const lo = Math.min(50, pct);
  const hi = Math.max(50, pct);
  const style = { "--lo": `${lo}%`, "--hi": `${hi}%` } as CSSProperties;
  return (
    <div className={`eq-band${className ? ` ${className}` : ""}`}>
      <span className="eq-value">{dbText(value)}</span>
      <div className="eq-track">
        <input
          type="range"
          className="eq-range"
          min={-EQ_MAX_DB}
          max={EQ_MAX_DB}
          step={0.5}
          value={value}
          style={style}
          aria-label={unit ? `${label} ${unit}` : label}
          aria-valuetext={`${dbText(value)} dB`}
          onChange={(e) => onInput(Number(e.target.value))}
          onPointerUp={onCommit}
          onKeyUp={onCommit}
          onDoubleClick={() => {
            onInput(0);
            onCommit();
          }}
        />
      </div>
      <span className="eq-label">{label}</span>
    </div>
  );
}

/** Rough picture of the curve: the band gains joined by a smooth line. */
function EqCurve({ gains }: { gains: number[] }) {
  const w = 500;
  const h = 80;
  const pts = gains.map((g, i) => [(i / (gains.length - 1)) * w, h / 2 - (g / EQ_MAX_DB) * (h / 2 - 6)] as const);
  let d = `M ${pts[0][0]} ${pts[0][1]}`;
  for (let i = 1; i < pts.length; i++) {
    const [x0, y0] = pts[i - 1];
    const [x1, y1] = pts[i];
    const mx = (x0 + x1) / 2;
    d += ` C ${mx} ${y0}, ${mx} ${y1}, ${x1} ${y1}`;
  }
  return (
    <svg className="eq-curve" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" aria-hidden="true">
      <line x1={0} x2={w} y1={h / 2} y2={h / 2} className="eq-zero" />
      <path d={`${d} L ${w} ${h} L 0 ${h} Z`} className="eq-area" />
      <path d={d} className="eq-line" />
    </svg>
  );
}
