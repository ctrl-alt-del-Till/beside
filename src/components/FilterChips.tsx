import { t } from "../i18n";
import { ChevronDown, X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { searchFilterOptions, type FilterOptions, type SearchFilters } from "../lib/search";
import { CAMELOT_CODES, compatibleKeys, keyName } from "../lib/keys";
import { Menu } from "./Menu";

interface Props {
  filters: SearchFilters;
  onChange: (f: SearchFilters) => void;
  revision: number;
}

type Open = { kind: "genre" | "rating" | "format" | "bpm" | "key"; x: number; y: number } | null;

const BPM_PRESETS: [number, number][] = [
  [70, 90],
  [90, 110],
  [118, 124],
  [120, 128],
  [125, 135],
  [140, 175],
];

export function FilterChips({ filters, onChange, revision }: Props) {
  const [options, setOptions] = useState<FilterOptions>({ genres: [], formats: [], keys: [] });
  const [open, setOpen] = useState<Open>(null);
  const [genreFilter, setGenreFilter] = useState("");

  useEffect(() => {
    searchFilterOptions().then(setOptions, console.error);
  }, [revision]);

  const openAt = (kind: NonNullable<Open>["kind"]) => (e: React.MouseEvent<HTMLElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    setOpen({ kind, x: r.left, y: r.bottom + 6 });
  };

  const toggle = (list: string[], value: string) =>
    list.includes(value) ? list.filter((v) => v !== value) : [...list, value];

  const bpmLabel =
    filters.bpmMin !== null || filters.bpmMax !== null
      ? `BPM ${filters.bpmMin ?? "…"}–${filters.bpmMax ?? "…"}`
      : null;

  return (
    <div className="filter-chips" role="toolbar" aria-label={t.chips.filter}>
      <Chip
        label={t.columns.genre}
        value={filters.genres.length ? summarize(filters.genres) : null}
        onOpen={openAt("genre")}
        onClear={() => onChange({ ...filters, genres: [] })}
      />
      <Chip
        label={t.columns.rating}
        value={filters.minRating ? `${"★".repeat(filters.minRating)}${filters.minRating < 5 ? "+" : ""}` : null}
        onOpen={openAt("rating")}
        onClear={() => onChange({ ...filters, minRating: null })}
      />
      <Chip
        label={t.smart.fields.format}
        value={filters.formats.length ? filters.formats.join(", ") : null}
        onOpen={openAt("format")}
        onClear={() => onChange({ ...filters, formats: [] })}
      />
      <span className={`chip${filters.hiRes ? " active" : ""}`}>
        <button className="chip-main" aria-pressed={filters.hiRes} title={t.quality.hiResHint(24)} onClick={() => onChange({ ...filters, hiRes: !filters.hiRes })}>
          {t.quality.hiRes}
        </button>
      </span>
      <Chip label="BPM" value={bpmLabel} onOpen={openAt("bpm")} onClear={() => onChange({ ...filters, bpmMin: null, bpmMax: null })} />
      <Chip
        label={t.columns.key}
        value={filters.keys.length ? summarize(filters.keys) : null}
        onOpen={openAt("key")}
        onClear={() => onChange({ ...filters, keys: [] })}
      />

      {open && (
        <Menu x={open.x} y={open.y} onClose={() => setOpen(null)}>
          {open.kind === "genre" && (
            <>
              <input
                className="menu-search"
                placeholder={t.chips.searchGenre}
                value={genreFilter}
                autoFocus
                onChange={(e) => setGenreFilter(e.target.value)}
              />
              <div className="menu-scroll">
                {options.genres
                  .filter((g) => g.toLowerCase().includes(genreFilter.toLowerCase()))
                  .map((g) => (
                    <label key={g} className="menu-item">
                      <input
                        type="checkbox"
                        checked={filters.genres.includes(g)}
                        onChange={() => onChange({ ...filters, genres: toggle(filters.genres, g) })}
                      />
                      {g}
                    </label>
                  ))}
                {options.genres.length === 0 && <div className="menu-empty">{t.chips.noGenres}</div>}
              </div>
            </>
          )}
          {open.kind === "key" && (
            <div className="key-picker">
              <div className="key-grid">
                {CAMELOT_CODES.map((k) => (
                  <button
                    key={k}
                    className={`key-cell${filters.keys.includes(k) ? " on" : ""}${k.endsWith("B") ? " major" : ""}`}
                    disabled={!options.keys.includes(k) && !filters.keys.includes(k)}
                    title={`${k} · ${keyName(k)}`}
                    onClick={() => onChange({ ...filters, keys: toggle(filters.keys, k) })}
                  >
                    <span className="key-code">{k}</span>
                    <span className="key-name">{keyName(k)}</span>
                  </button>
                ))}
              </div>
              {filters.keys.length === 1 && (
                <button className="menu-item" onClick={() => onChange({ ...filters, keys: compatibleKeys(filters.keys[0]) })}>
                  {t.chips.addCompatible}
                </button>
              )}
            </div>
          )}
          {open.kind === "rating" &&
            [5, 4, 3, 2, 1].map((r) => (
              <button
                key={r}
                className={`menu-item${filters.minRating === r ? " checked" : ""}`}
                onClick={() => {
                  onChange({ ...filters, minRating: filters.minRating === r ? null : r });
                  setOpen(null);
                }}
              >
                <span className="menu-stars">{"★".repeat(r)}</span>
                {r === 5 ? t.chips.exactly5 : t.chips.orMore(r)}
              </button>
            ))}
          {open.kind === "format" &&
            options.formats.map((f) => (
              <label key={f} className="menu-item">
                <input
                  type="checkbox"
                  checked={filters.formats.includes(f)}
                  onChange={() => onChange({ ...filters, formats: toggle(filters.formats, f) })}
                />
                {f}
              </label>
            ))}
          {open.kind === "bpm" && <BpmEditor filters={filters} onChange={onChange} />}
        </Menu>
      )}
    </div>
  );
}

function Chip({ label, value, onOpen, onClear }: { label: string; value: string | null; onOpen: (e: React.MouseEvent<HTMLElement>) => void; onClear: () => void }) {
  return (
    <span className={`chip${value ? " active" : ""}`}>
      <button className="chip-main" onClick={onOpen} aria-haspopup="menu">
        {value ? <ChipValue label={label}>{value}</ChipValue> : label}
        {!value && <ChevronDown size={14} />}
      </button>
      {value && (
        <button className="chip-clear" onClick={onClear} aria-label={t.chips.remove(label)}>
          <X size={12} />
        </button>
      )}
    </span>
  );
}

function ChipValue({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <span className="chip-label">{label}:</span> {children}
    </>
  );
}

function BpmEditor({ filters, onChange }: Pick<Props, "filters" | "onChange">) {
  const [min, setMin] = useState(filters.bpmMin?.toString() ?? "");
  const [max, setMax] = useState(filters.bpmMax?.toString() ?? "");
  const apply = (lo: string, hi: string) => {
    const parse = (s: string) => (s.trim() === "" || Number.isNaN(Number(s)) ? null : Number(s));
    onChange({ ...filters, bpmMin: parse(lo), bpmMax: parse(hi) });
  };
  return (
    <div className="bpm-editor">
      <div className="bpm-inputs">
        <input inputMode="numeric" placeholder={t.chips.from} value={min} autoFocus onChange={(e) => { setMin(e.target.value); apply(e.target.value, max); }} />
        <span>–</span>
        <input inputMode="numeric" placeholder={t.chips.to} value={max} onChange={(e) => { setMax(e.target.value); apply(min, e.target.value); }} />
      </div>
      <div className="bpm-presets">
        {BPM_PRESETS.map(([lo, hi]) => (
          <button
            key={`${lo}-${hi}`}
            className="bpm-preset"
            onClick={() => {
              setMin(String(lo));
              setMax(String(hi));
              apply(String(lo), String(hi));
            }}
          >
            {lo}–{hi}
          </button>
        ))}
      </div>
    </div>
  );
}

function summarize(values: string[]): string {
  return values.length <= 2 ? values.join(", ") : `${values[0]} +${values.length - 1}`;
}
