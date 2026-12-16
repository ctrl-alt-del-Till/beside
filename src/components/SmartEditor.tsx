import { t } from "../i18n";
import { FolderTree, Plus, Shuffle, Sparkles, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { searchFilterOptions } from "../lib/search";
import {
  FIELDS,
  fieldKind,
  group,
  newSeed,
  OP_LABELS,
  opsFor,
  rule,
  smartPreview,
  SORTS,
  TEMPLATES,
  type Field,
  type Group,
  type LimitUnit,
  type Node,
  type Op,
  type Preview,
  type Rule,
  type SmartRules,
} from "../lib/smart";
import { formatLongDuration } from "../lib/views";
import { modalRoot } from "../lib/modal";

interface Props {
  title: string;
  initialName: string;
  initialRules: SmartRules;
  onSave: (name: string, rules: SmartRules) => void;
  onCancel: () => void;
}

const MAX_DEPTH = 3;

export function SmartEditor({ title, initialName, initialRules, onSave, onCancel }: Props) {
  const [name, setName] = useState(initialName);
  const [rules, setRules] = useState<SmartRules>(initialRules);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [suggestions, setSuggestions] = useState<{ genres: string[]; formats: string[] }>({ genres: [], formats: [] });
  const request = useRef(0);

  useEffect(() => {
    searchFilterOptions().then(setSuggestions, console.error);
  }, []);

  // Live match count while editing.
  useEffect(() => {
    const id = ++request.current;
    const t = window.setTimeout(() => {
      smartPreview(rules).then((p) => id === request.current && setPreview(p), () => id === request.current && setPreview(null));
    }, 120);
    return () => clearTimeout(t);
  }, [rules]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onCancel();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onCancel]);

  const setLimit = (patch: Partial<{ value: number; unit: LimitUnit }> | null) =>
    setRules((r) => ({ ...r, limit: patch === null ? null : { value: 50, unit: "songs", ...r.limit, ...patch } }));

  return createPortal(
    <div className="modal-backdrop" onMouseDown={onCancel}>
      <div className="smart-editor" role="dialog" aria-label={title} onMouseDown={(e) => e.stopPropagation()}>
        <div className="smart-head">
          <Sparkles size={18} className="accent" />
          <h2>{title}</h2>
          <select
            className="smart-select template-select"
            value=""
            onChange={(e) => {
              const tpl = TEMPLATES.find((x) => x.name === e.target.value);
              if (!tpl) return;
              setRules(tpl.rules());
              if (!name.trim() || name === initialName) setName(tpl.name);
            }}
            aria-label={t.smart.template}
          >
            <option value="">{t.smart.chooseTemplate}</option>
            {TEMPLATES.map((tpl) => (
              <option key={tpl.name} value={tpl.name}>
                {tpl.name}
              </option>
            ))}
          </select>
        </div>

        <label className="smart-name">
          <span>{t.smart.name}</span>
          <input className="picker-input" value={name} onChange={(e) => setName(e.target.value)} autoFocus />
        </label>

        <datalist id="smart-genres">
          {suggestions.genres.map((g) => (
            <option key={g} value={g} />
          ))}
        </datalist>
        <datalist id="smart-formats">
          {suggestions.formats.map((f) => (
            <option key={f} value={f} />
          ))}
        </datalist>
        <div className="smart-rules">
          <GroupEditor
            group={rules.root}
            depth={0}
            suggestions={suggestions}
            onChange={(root) => setRules((r) => ({ ...r, root }))}
          />
        </div>

        <div className="smart-options">
          <label className="smart-check">
            <input type="checkbox" checked={rules.limit !== null} onChange={(e) => setLimit(e.target.checked ? {} : null)} />
            {t.smart.limitTo}
          </label>
          <input
            className="smart-input narrow"
            type="number"
            min={1}
            disabled={!rules.limit}
            value={rules.limit?.value ?? 50}
            onChange={(e) => setLimit({ value: Math.max(1, Number(e.target.value) || 1) })}
          />
          <select className="smart-select" disabled={!rules.limit} value={rules.limit?.unit ?? "songs"} onChange={(e) => setLimit({ unit: e.target.value as LimitUnit })}>
            <option value="songs">{t.smart.units.songs}</option>
            <option value="minutes">{t.smart.units.minutes}</option>
            <option value="hours">{t.smart.units.hours}</option>
          </select>
          <span className="smart-sep">{t.smart.sortedBy}</span>
          <select className="smart-select" value={rules.sort} onChange={(e) => setRules((r) => ({ ...r, sort: e.target.value as SmartRules["sort"] }))}>
            {SORTS.map((s) => (
              <option key={s.id} value={s.id}>
                {s.label}
              </option>
            ))}
          </select>
          {rules.sort === "random" && (
            <button className="icon-btn" title={t.smart.reshuffle} aria-label={t.smart.reshuffle} onClick={() => setRules((r) => ({ ...r, seed: newSeed() }))}>
              <Shuffle size={16} />
            </button>
          )}
        </div>

        <div className="smart-foot">
          <span className="smart-count" aria-live="polite">
            {preview
              ? `${t.smart.matches(preview.count)}${preview.count ? ` · ${formatLongDuration(preview.durationMs)}` : ""}`
              : "…"}
          </span>
          <button className="btn" onClick={onCancel}>
            {t.common.cancel}
          </button>
          <button className="btn primary" onClick={() => onSave(name, rules)}>
            {t.smart.save}
          </button>
        </div>
      </div>
    </div>,
    modalRoot(),
  );
}

function GroupEditor({
  group: g,
  depth,
  suggestions,
  onChange,
  onRemove,
}: {
  group: Group;
  depth: number;
  suggestions: { genres: string[]; formats: string[] };
  onChange: (g: Group) => void;
  onRemove?: () => void;
}) {
  const update = (i: number, node: Node | null) => {
    const rules = [...g.rules];
    if (node === null) rules.splice(i, 1);
    else rules[i] = node;
    onChange({ ...g, rules });
  };

  return (
    <div className={`smart-group${depth > 0 ? " nested" : ""}`}>
      <div className="smart-group-head">
        <span>{depth === 0 ? t.smart.tracksThat : t.smart.groupThat}</span>
        <select className="smart-select" value={g.match} onChange={(e) => onChange({ ...g, match: e.target.value as Group["match"] })}>
          <option value="all">{t.smart.all}</option>
          <option value="any">{t.smart.any}</option>
        </select>
        <span>{t.smart.ofTheseRules}</span>
        {onRemove && (
          <button className="icon-btn small push-right" onClick={onRemove} aria-label={t.smart.removeGroup} title={t.smart.removeGroup}>
            <Trash2 size={14} />
          </button>
        )}
      </div>
      {g.rules.map((node, i) =>
        node.type === "rule" ? (
          <RuleEditor key={i} rule={node} onChange={(r) => update(i, r)} onRemove={() => update(i, null)} />
        ) : (
          <GroupEditor key={i} group={node} depth={depth + 1} suggestions={suggestions} onChange={(ng) => update(i, ng)} onRemove={() => update(i, null)} />
        ),
      )}
      {g.rules.length === 0 && <div className="smart-empty">{t.smart.noRule}</div>}
      <div className="smart-group-actions">
        <button className="btn small-btn" onClick={() => onChange({ ...g, rules: [...g.rules, rule("genre", "is", "")] })}>
          <Plus size={14} /> {t.smart.rule}
        </button>
        {depth < MAX_DEPTH && (
          <button className="btn small-btn" onClick={() => onChange({ ...g, rules: [...g.rules, group("any", [rule("genre", "is", "")])] })}>
            <FolderTree size={14} /> {t.smart.group}
          </button>
        )}
      </div>
    </div>
  );
}

function RuleEditor({
  rule: r,
  onChange,
  onRemove,
}: {
  rule: Rule;
  onChange: (r: Rule) => void;
  onRemove: () => void;
}) {
  const kind = fieldKind(r.field);
  const ops = opsFor(r.field);
  const listId = r.field === "genre" ? "smart-genres" : r.field === "format" ? "smart-formats" : undefined;

  const changeField = (field: Field) => {
    const nextOps = opsFor(field);
    const op = nextOps.includes(r.op) ? r.op : nextOps[0];
    const keepValue = fieldKind(field) === kind;
    onChange({ ...r, field, op, value: keepValue ? r.value : "", value2: keepValue ? r.value2 : "" });
  };

  const valueInput = (value: string, set: (v: string) => void, placeholder?: string) =>
    kind === "rating" ? (
      <select className="smart-select" value={value || "0"} onChange={(e) => set(e.target.value)}>
        {[0, 1, 2, 3, 4, 5].map((n) => (
          <option key={n} value={n}>
            {n === 0 ? "keine Sterne" : "★".repeat(n)}
          </option>
        ))}
      </select>
    ) : (
      <input
        className={`smart-input${kind === "text" || kind === "search" ? "" : " narrow"}`}
        inputMode={kind === "text" || kind === "search" ? undefined : "decimal"}
        list={listId}
        placeholder={placeholder}
        value={value}
        onChange={(e) => set(e.target.value)}
      />
    );

  return (
    <div className="smart-rule">
      <select className="smart-select" value={r.field} onChange={(e) => changeField(e.target.value as Field)} aria-label={t.smart.field}>
        {FIELDS.map((f) => (
          <option key={f.id} value={f.id}>
            {f.label}
          </option>
        ))}
      </select>
      <select className="smart-select" value={r.op} onChange={(e) => onChange({ ...r, op: e.target.value as Op })} aria-label={t.smart.condition}>
        {ops.map((o) => (
          <option key={o} value={o}>
            {OP_LABELS[o]}
          </option>
        ))}
      </select>
      {r.op !== "never" && valueInput(r.value, (value) => onChange({ ...r, value }), kind === "date" ? t.smart.daysPlaceholder : undefined)}
      {r.op === "between" && (
        <>
          <span className="smart-sep">{t.smart.and}</span>
          {valueInput(r.value2, (value2) => onChange({ ...r, value2 }))}
        </>
      )}
      {(r.op === "inLastDays" || r.op === "notInLastDays") && <span className="smart-sep">{t.smart.days}</span>}
      <button className="icon-btn small push-right" onClick={onRemove} aria-label={t.smart.removeRule} title={t.smart.removeRule}>
        <Trash2 size={14} />
      </button>
    </div>
  );
}
