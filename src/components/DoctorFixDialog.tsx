import { ArrowRight, Stethoscope } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { t } from "../i18n";
import { doctorApply, tagHistory, type Finding } from "../lib/doctor";
import { errorText } from "../lib/errors";
import type { EditResult, TagChanges } from "../lib/views";
import { modalRoot } from "../lib/modal";

/** Key of one proposed change. */
const keyOf = (trackId: number, field: string) => `${trackId}:${field}`;

/**
 * Comparison old → new for every file of one finding. Only empty fields are preselected; every
 * other change has to be ticked. Writing goes through the backup and appears in the history.
 */
export function DoctorFixDialog({ finding, onCancel, onDone }: { finding: Finding; onCancel: () => void; onDone: (r: EditResult) => void }) {
  const all = useMemo(() => finding.tracks.flatMap((tr) => tr.fixes.map((f) => keyOf(tr.trackId, f.field))), [finding]);
  const [chosen, setChosen] = useState<Set<string>>(
    () => new Set(finding.tracks.flatMap((tr) => tr.fixes.filter((f) => f.fillsEmpty).map((f) => keyOf(tr.trackId, f.field)))),
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [backupsOff, setBackupsOff] = useState(false);
  useEffect(() => {
    tagHistory().then((h) => setBackupsOff(h.maxGb === 0), console.error);
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !saving && onCancel();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [saving, onCancel]);

  const toggle = (k: string) =>
    setChosen((s) => {
      const n = new Set(s);
      if (n.has(k)) n.delete(k);
      else n.add(k);
      return n;
    });
  const files = finding.tracks.filter((tr) => tr.fixes.some((f) => chosen.has(keyOf(tr.trackId, f.field)))).length;

  const save = async () => {
    setSaving(true);
    setError(null);
    const items = finding.tracks
      .map((tr) => {
        const changes: Record<string, string> = {};
        for (const f of tr.fixes) if (chosen.has(keyOf(tr.trackId, f.field))) changes[f.field] = f.new;
        return { trackId: tr.trackId, changes: changes as TagChanges };
      })
      .filter((i) => Object.keys(i.changes).length > 0);
    try {
      onDone(await doctorApply(finding.title || finding.subtitle, items));
    } catch (e) {
      setError(errorText(e));
      setSaving(false);
    }
  };

  return createPortal(
    <div className="modal-backdrop" onMouseDown={() => !saving && onCancel()}>
      <div className="lyrics-dialog doctor-dialog" role="dialog" aria-label={t.doctor.review} onMouseDown={(e) => e.stopPropagation()}>
        <div className="smart-head">
          <Stethoscope size={18} className="accent" />
          <h2>
            {t.doctor.kinds[finding.kind]}: {finding.title || t.doctor.noAlbum}
          </h2>
        </div>
        <p className="doctor-path static" title={finding.path}>{finding.path}</p>
        <p className="muted tag-hint">{t.doctor.fixHint}</p>
        {backupsOff && <p className="doctor-safety off">{t.doctor.safetyOff}</p>}
        <label className="dup-toggle">
          <input
            type="checkbox"
            checked={chosen.size === all.length}
            ref={(el) => {
              if (el) el.indeterminate = chosen.size > 0 && chosen.size < all.length;
            }}
            onChange={() => setChosen(chosen.size === all.length ? new Set() : new Set(all))}
          />
          {t.doctor.selectAll(all.length)}
        </label>
        <div className="doctor-fixes">
          {finding.tracks.map((tr) => (
            <div key={tr.trackId} className="doctor-fix-file">
              <div className="doctor-fix-name" title={tr.file}>{tr.file}</div>
              {tr.fixes.map((f) => {
                const k = keyOf(tr.trackId, f.field);
                return (
                  <label key={k} className={`doctor-fix${chosen.has(k) ? " on" : ""}`}>
                    <input type="checkbox" checked={chosen.has(k)} onChange={() => toggle(k)} />
                    <span className="doctor-fix-field">{t.history.fields[f.field as keyof typeof t.history.fields] ?? f.field}</span>
                    <span className="doctor-fix-old">{f.old || t.doctor.empty}</span>
                    <ArrowRight size={13} className="muted" />
                    <span className="doctor-fix-new">{f.new || t.doctor.empty}</span>
                  </label>
                );
              })}
            </div>
          ))}
        </div>
        {error && <p className="error">{error}</p>}
        <div className="smart-foot">
          <span className="smart-count">{saving ? t.doctor.writing : chosen.size ? t.doctor.summary(chosen.size, files) : ""}</span>
          <button className="btn" onClick={onCancel} disabled={saving}>
            {t.common.cancel}
          </button>
          <button className="btn primary" onClick={save} disabled={saving || chosen.size === 0}>
            {backupsOff ? t.doctor.writeNoBackup : t.doctor.write}
          </button>
        </div>
      </div>
    </div>,
    modalRoot(),
  );
}
