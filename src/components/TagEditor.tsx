import { errorText } from "../lib/errors";
import { t } from "../i18n";
import { open } from "@tauri-apps/plugin-dialog";
import { ImageMinus, ImagePlus, Tags } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { editTags, imagePreview, type EditResult, type TagChanges, type TrackRow } from "../lib/views";
import { modalRoot } from "../lib/modal";

interface Props {
  tracks: TrackRow[];
  onDone: (result: EditResult) => void;
  onCancel: () => void;
}

type Key = keyof TagChanges;

const FIELDS: { key: Key; label: string; wide?: boolean; get: (t: TrackRow) => string }[] = [
  { key: "title", label: t.columns.title, wide: true, get: (t) => t.title },
  { key: "artist", label: t.columns.artist, wide: true, get: (t) => t.artist },
  { key: "albumArtist", label: t.tags.albumArtist, wide: true, get: (t) => t.albumArtist },
  { key: "album", label: t.columns.album, wide: true, get: (t) => t.album },
  { key: "genre", label: t.columns.genre, get: (t) => t.genre ?? "" },
  { key: "year", label: t.columns.year, get: (t) => (t.year ? String(t.year) : "") },
  { key: "trackNo", label: t.tags.track, get: (t) => (t.trackNo ? String(t.trackNo) : "") },
  { key: "discNo", label: t.tags.disc, get: (t) => (t.discNo ? String(t.discNo) : "") },
  { key: "bpm", label: t.columns.bpm, get: (t) => (t.bpm ? String(Math.round(t.bpm)) : "") },
  { key: "musicalKey", label: t.columns.key, get: (t) => t.musicalKey ?? "" },
];

/** Value shared by all tracks, or `null` if they differ. */
function common(tracks: TrackRow[], get: (t: TrackRow) => string): string | null {
  const first = get(tracks[0]);
  return tracks.every((t) => get(t) === first) ? first : null;
}

export function TagEditor({ tracks, onDone, onCancel }: Props) {
  const many = tracks.length > 1;
  const initial = useMemo(() => {
    const out: Record<string, string | null> = {};
    for (const f of FIELDS) out[f.key] = common(tracks, f.get);
    out.comment = common(tracks, (t) => t.comment ?? "");
    return out;
  }, [tracks]);

  const [values, setValues] = useState<Record<string, string>>(() =>
    Object.fromEntries(Object.entries(initial).map(([k, v]) => [k, v ?? ""])),
  );
  const [dirty, setDirty] = useState<Set<Key>>(new Set());
  const [coverPath, setCoverPath] = useState<string | null>(null);
  const [coverPreview, setCoverPreview] = useState<string | null>(null);
  const [removeCover, setRemoveCover] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !saving && onCancel();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onCancel, saving]);

  useEffect(() => () => {
    if (coverPreview) URL.revokeObjectURL(coverPreview);
  }, [coverPreview]);

  const change = (key: Key, value: string) => {
    setValues((v) => ({ ...v, [key]: value }));
    setDirty((d) => new Set(d).add(key));
  };

  const pickCover = async () => {
    const path = await open({ multiple: false, title: t.tags.pickCover, filters: [{ name: t.tags.images, extensions: ["jpg", "jpeg", "png", "webp"] }] });
    if (typeof path !== "string") return;
    try {
      const bytes = await imagePreview(path);
      setCoverPreview(URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" })));
      setCoverPath(path);
      setRemoveCover(false);
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const save = async () => {
    const changes: TagChanges = {};
    for (const key of dirty) {
      // Back to the original (or still empty in a mixed field): nothing to write.
      if (values[key] === (initial[key] ?? "")) continue;
      changes[key] = values[key];
    }
    setSaving(true);
    setError(null);
    try {
      onDone(await editTags(tracks.map((t) => t.id), changes, coverPath, removeCover));
    } catch (e) {
      setError(errorText(e));
      setSaving(false);
    }
  };

  const nothingChanged = dirty.size === 0 && !coverPath && !removeCover;

  return createPortal(
    <div className="modal-backdrop" onMouseDown={() => !saving && onCancel()}>
      <div className="tag-editor" role="dialog" aria-label={t.tags.dialogLabel} onMouseDown={(e) => e.stopPropagation()}>
        <div className="smart-head">
          <Tags size={18} className="accent" />
          <h2>{many ? t.tags.titleMany(tracks.length) : t.tags.titleOne(tracks[0].title)}</h2>
        </div>
        <p className="muted tag-hint">
          {many ? t.tags.writesMany : t.tags.writesOne}
          {many && t.tags.mixedHint}
        </p>

        <div className="tag-body">
          <div className="tag-fields">
            {FIELDS.map((f) => (
              <label key={f.key} className={`tag-field${f.wide ? " wide" : ""}${dirty.has(f.key) ? " dirty" : ""}`}>
                <span>{f.label}</span>
                <input
                  className="smart-input"
                  value={values[f.key]}
                  placeholder={initial[f.key] === null && !dirty.has(f.key) ? t.tags.mixed : ""}
                  onChange={(e) => change(f.key, e.target.value)}
                  inputMode={["year", "trackNo", "discNo", "bpm"].includes(f.key) ? "numeric" : undefined}
                />
              </label>
            ))}
            <label className={`tag-field wide${dirty.has("comment") ? " dirty" : ""}`}>
              <span>{t.columns.comment}</span>
              <textarea
                className="smart-input tag-comment"
                rows={3}
                value={values.comment}
                placeholder={initial.comment === null && !dirty.has("comment") ? t.tags.mixed : ""}
                onChange={(e) => change("comment", e.target.value)}
              />
            </label>
          </div>

          <div className="tag-cover">
            <div className="tag-cover-box">
              {coverPreview ? (
                <img src={coverPreview} alt={t.tags.newCover} />
              ) : (
                <span className="muted">{removeCover ? t.tags.coverRemoved : t.tags.coverKept}</span>
              )}
            </div>
            <button className="btn" onClick={pickCover}>
              <ImagePlus size={16} /> {t.tags.chooseCover}
            </button>
            <button
              className={`btn${removeCover ? " danger" : ""}`}
              onClick={() => {
                setRemoveCover((r) => !r);
                setCoverPath(null);
                setCoverPreview(null);
              }}
            >
              <ImageMinus size={16} /> {removeCover ? t.tags.keepCover : t.tags.removeCover}
            </button>
          </div>
        </div>

        {error && <p className="error">{error}</p>}
        <div className="smart-foot">
          <span className="smart-count">{saving ? t.tags.writing(tracks.length) : ""}</span>
          <button className="btn" onClick={onCancel} disabled={saving}>
            {t.common.cancel}
          </button>
          <button className="btn primary" onClick={save} disabled={saving || nothingChanged}>
            {t.tags.save(tracks.length)}
          </button>
        </div>
      </div>
    </div>,
    modalRoot(),
  );
}
