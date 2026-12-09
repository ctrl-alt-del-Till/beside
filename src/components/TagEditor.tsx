import { open } from "@tauri-apps/plugin-dialog";
import { ImageMinus, ImagePlus, Tags } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { editTags, imagePreview, type EditResult, type TagChanges, type TrackRow } from "../lib/views";

interface Props {
  tracks: TrackRow[];
  onDone: (result: EditResult) => void;
  onCancel: () => void;
}

type Key = keyof TagChanges;

const FIELDS: { key: Key; label: string; wide?: boolean; get: (t: TrackRow) => string }[] = [
  { key: "title", label: "Titel", wide: true, get: (t) => t.title },
  { key: "artist", label: "Künstler", wide: true, get: (t) => t.artist },
  { key: "albumArtist", label: "Albumkünstler", wide: true, get: (t) => t.albumArtist },
  { key: "album", label: "Album", wide: true, get: (t) => t.album },
  { key: "genre", label: "Genre", get: (t) => t.genre ?? "" },
  { key: "year", label: "Jahr", get: (t) => (t.year ? String(t.year) : "") },
  { key: "trackNo", label: "Track", get: (t) => (t.trackNo ? String(t.trackNo) : "") },
  { key: "discNo", label: "Disc", get: (t) => (t.discNo ? String(t.discNo) : "") },
  { key: "bpm", label: "BPM", get: (t) => (t.bpm ? String(Math.round(t.bpm)) : "") },
  { key: "musicalKey", label: "Tonart", get: (t) => t.musicalKey ?? "" },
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
    const path = await open({ multiple: false, title: "Cover wählen", filters: [{ name: "Bilder", extensions: ["jpg", "jpeg", "png", "webp"] }] });
    if (typeof path !== "string") return;
    try {
      const bytes = await imagePreview(path);
      setCoverPreview(URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" })));
      setCoverPath(path);
      setRemoveCover(false);
      setError(null);
    } catch (e) {
      setError(String(e));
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
      setError(String(e));
      setSaving(false);
    }
  };

  const nothingChanged = dirty.size === 0 && !coverPath && !removeCover;

  return createPortal(
    <div className="modal-backdrop" onMouseDown={() => !saving && onCancel()}>
      <div className="tag-editor" role="dialog" aria-label="Tags bearbeiten" onMouseDown={(e) => e.stopPropagation()}>
        <div className="smart-head">
          <Tags size={18} className="accent" />
          <h2>{many ? `Tags von ${tracks.length} Titeln bearbeiten` : `Tags bearbeiten: ${tracks[0].title}`}</h2>
        </div>
        <p className="muted tag-hint">
          Änderungen werden direkt in {many ? "die Dateien" : "die Datei"} geschrieben.
          {many && " Felder mit „Verschiedene Werte“ bleiben unverändert, solange du nichts hineinschreibst. Ein geleertes Feld wird in allen Dateien entfernt."}
        </p>

        <div className="tag-body">
          <div className="tag-fields">
            {FIELDS.map((f) => (
              <label key={f.key} className={`tag-field${f.wide ? " wide" : ""}${dirty.has(f.key) ? " dirty" : ""}`}>
                <span>{f.label}</span>
                <input
                  className="smart-input"
                  value={values[f.key]}
                  placeholder={initial[f.key] === null && !dirty.has(f.key) ? "Verschiedene Werte" : ""}
                  onChange={(e) => change(f.key, e.target.value)}
                  inputMode={["year", "trackNo", "discNo", "bpm"].includes(f.key) ? "numeric" : undefined}
                />
              </label>
            ))}
            <label className={`tag-field wide${dirty.has("comment") ? " dirty" : ""}`}>
              <span>Kommentar</span>
              <textarea
                className="smart-input tag-comment"
                rows={3}
                value={values.comment}
                placeholder={initial.comment === null && !dirty.has("comment") ? "Verschiedene Werte" : ""}
                onChange={(e) => change("comment", e.target.value)}
              />
            </label>
          </div>

          <div className="tag-cover">
            <div className="tag-cover-box">
              {coverPreview ? (
                <img src={coverPreview} alt="Neues Cover" />
              ) : (
                <span className="muted">{removeCover ? "Cover wird entfernt" : "Cover bleibt, wie es ist"}</span>
              )}
            </div>
            <button className="btn" onClick={pickCover}>
              <ImagePlus size={16} /> Cover wählen …
            </button>
            <button
              className={`btn${removeCover ? " danger" : ""}`}
              onClick={() => {
                setRemoveCover((r) => !r);
                setCoverPath(null);
                setCoverPreview(null);
              }}
            >
              <ImageMinus size={16} /> {removeCover ? "Doch behalten" : "Cover entfernen"}
            </button>
          </div>
        </div>

        {error && <p className="error">{error}</p>}
        <div className="smart-foot">
          <span className="smart-count">{saving ? `Schreibe ${tracks.length} Datei${many ? "en" : ""} …` : ""}</span>
          <button className="btn" onClick={onCancel} disabled={saving}>
            Abbrechen
          </button>
          <button className="btn primary" onClick={save} disabled={saving || nothingChanged}>
            In {many ? `${tracks.length} Dateien` : "Datei"} speichern
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
