import { errorText } from "../lib/errors";
import { t } from "../i18n";
import { Mic2 } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { LYRICS_SAVED_EVENT, lyricsLookup, lyricsSave, onLyricsProgress, type LyricsCandidate } from "../lib/lyrics";
import type { EditResult, TrackRow } from "../lib/views";
import { modalRoot } from "../lib/modal";

interface Props {
  tracks: TrackRow[];
  onDone: (result: EditResult) => void;
  onCancel: () => void;
}


/** Looks up lyrics at LRCLIB, shows a preview and writes the chosen ones into the files. */
export function LyricsDialog({ tracks, onDone, onCancel }: Props) {
  const [results, setResults] = useState<LyricsCandidate[] | null>(null);
  const [progress, setProgress] = useState({ done: 0, total: tracks.length });
  const [chosen, setChosen] = useState<Set<number>>(new Set());
  const [previewId, setPreviewId] = useState<number | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const byId = useMemo(() => new Map(tracks.map((t) => [t.id, t])), [tracks]);

  useEffect(() => {
    let alive = true;
    const un = onLyricsProgress((p) => alive && setProgress(p));
    lyricsLookup(tracks.map((t) => t.id)).then(
      (r) => {
        if (!alive) return;
        setResults(r);
        // Only missing lyrics are preselected; replacing existing ones is a deliberate choice.
        setChosen(new Set(r.filter((c) => c.status === "found" && !c.hasExisting).map((c) => c.trackId)));
        setPreviewId((r.find((c) => c.status === "found") ?? r[0])?.trackId ?? null);
      },
      (e) => alive && setError(errorText(e)),
    );
    return () => {
      alive = false;
      un.then((f) => f());
    };
  }, [tracks]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !saving && onCancel();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [saving, onCancel]);

  const preview = results?.find((c) => c.trackId === previewId) ?? null;
  const replacing = results?.filter((c) => chosen.has(c.trackId) && c.hasExisting).length ?? 0;
  const many = tracks.length > 1;
  // Lookup done (or failed) without anything to write: only "close" makes sense.
  const nothingFound = (results !== null && !results.some((c) => c.status === "found")) || (results === null && error !== null);

  const toggle = (id: number) =>
    setChosen((s) => {
      const n = new Set(s);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });

  const save = async () => {
    if (!results) return;
    setSaving(true);
    setError(null);
    try {
      const items = results
        .filter((c) => chosen.has(c.trackId) && c.plain)
        .map((c) => ({ trackId: c.trackId, plain: c.plain!, synced: c.synced }));
      const r = await lyricsSave(items);
      window.dispatchEvent(new Event(LYRICS_SAVED_EVENT));
      onDone(r);
    } catch (e) {
      setError(errorText(e));
      setSaving(false);
    }
  };

  return createPortal(
    <div className="modal-backdrop" onMouseDown={() => !saving && onCancel()}>
      <div className="lyrics-dialog" role="dialog" aria-label={t.lyrics.dialogLabel} onMouseDown={(e) => e.stopPropagation()}>
        <div className="smart-head">
          <Mic2 size={18} className="accent" />
          <h2>{many ? t.lyrics.titleMany(tracks.length) : t.lyrics.titleOne(tracks[0].title)}</h2>
        </div>
        <p className="muted tag-hint">{t.lyrics.source}</p>

        {!results && !error && (
          <p className="muted">
            {progress.total > 1 ? t.lyrics.searchingOf(Math.min(progress.done + 1, progress.total), progress.total) : t.lyrics.searching}
          </p>
        )}

        {results && (
          <div className={`lyrics-body${many ? "" : " single"}`}>
            {many && (
              <ul className="lyrics-results" role="listbox" aria-label={t.lyrics.results}>
                {results.map((c) => {
                  const track = byId.get(c.trackId);
                  const selectable = c.status === "found";
                  return (
                    <li
                      key={c.trackId}
                      role="option"
                      aria-selected={c.trackId === previewId}
                      className={`lyrics-result${c.trackId === previewId ? " active" : ""}`}
                      onClick={() => setPreviewId(c.trackId)}
                    >
                      <input
                        type="checkbox"
                        checked={chosen.has(c.trackId)}
                        disabled={!selectable}
                        aria-label={t.lyrics.take(track?.title ?? "")}
                        onClick={(e) => e.stopPropagation()}
                        onChange={() => toggle(c.trackId)}
                      />
                      <span className="lyrics-result-title">{track?.title ?? c.trackId}</span>
                      {c.synced && <span className="lyrics-tag">{t.lyrics.synced}</span>}
                      <span className={`lyrics-status ${c.status}`}>{t.lyrics.status[c.status]}</span>
                    </li>
                  );
                })}
              </ul>
            )}
            <div className="lyrics-preview">
              {preview?.status === "found" && (
                <>
                  <div className="lyrics-preview-meta muted">
                    {preview.synced ? t.lyrics.withSynced : t.lyrics.plainOnly}
                    {preview.hasExisting && t.lyrics.replacesExisting}
                  </div>
                  <pre className="lyrics-text">{preview.plain}</pre>
                </>
              )}
              {preview?.status === "instrumental" && <p className="muted">{t.lyrics.instrumental}</p>}
              {preview?.status === "notFound" && <p className="muted">{t.lyrics.notFound}</p>}
              {preview?.status === "error" && <p className="error">{errorText(preview.error)}</p>}
            </div>
          </div>
        )}

        {error && <p className="error">{error}</p>}
        <div className="smart-foot">
          <span className="smart-count">
            {saving ? t.lyrics.writing : results && replacing > 0 ? t.lyrics.replacing(replacing) : ""}
          </span>
          <button className={`btn${nothingFound ? " primary" : ""}`} onClick={onCancel} disabled={saving}>
            {nothingFound ? t.common.close : t.common.cancel}
          </button>
          {!nothingFound && (
            <button className="btn primary" onClick={save} disabled={saving || chosen.size === 0}>
              {t.lyrics.write(chosen.size)}
            </button>
          )}
        </div>
      </div>
    </div>,
    modalRoot(),
  );
}
