import { Mic2 } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { LYRICS_SAVED_EVENT, lyricsLookup, lyricsSave, onLyricsProgress, type LyricsCandidate } from "../lib/lyrics";
import type { EditResult, TrackRow } from "../lib/views";

interface Props {
  tracks: TrackRow[];
  onDone: (result: EditResult) => void;
  onCancel: () => void;
}

const STATUS_TEXT: Record<LyricsCandidate["status"], string> = {
  found: "gefunden",
  instrumental: "Instrumental",
  notFound: "nicht gefunden",
  error: "Fehler",
};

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
        setChosen(new Set(r.filter((c) => c.status === "found").map((c) => c.trackId)));
        setPreviewId((r.find((c) => c.status === "found") ?? r[0])?.trackId ?? null);
      },
      (e) => alive && setError(String(e)),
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
      setError(String(e));
      setSaving(false);
    }
  };

  return createPortal(
    <div className="modal-backdrop" onMouseDown={() => !saving && onCancel()}>
      <div className="lyrics-dialog" role="dialog" aria-label="Songtexte suchen" onMouseDown={(e) => e.stopPropagation()}>
        <div className="smart-head">
          <Mic2 size={18} className="accent" />
          <h2>{many ? `Songtexte für ${tracks.length} Titel` : `Songtext: ${tracks[0].title}`}</h2>
        </div>
        <p className="muted tag-hint">Quelle: LRCLIB. Nichts wird geschrieben, bevor du bestätigst.</p>

        {!results && !error && (
          <p className="muted">
            Suche {progress.total > 1 ? `${Math.min(progress.done + 1, progress.total)} von ${progress.total}` : ""} …
          </p>
        )}

        {results && (
          <div className={`lyrics-body${many ? "" : " single"}`}>
            {many && (
              <ul className="lyrics-results" role="listbox" aria-label="Ergebnisse">
                {results.map((c) => {
                  const t = byId.get(c.trackId);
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
                        aria-label={`${t?.title ?? ""} übernehmen`}
                        onClick={(e) => e.stopPropagation()}
                        onChange={() => toggle(c.trackId)}
                      />
                      <span className="lyrics-result-title">{t?.title ?? c.trackId}</span>
                      {c.synced && <span className="lyrics-tag">synchron</span>}
                      <span className={`lyrics-status ${c.status}`}>{STATUS_TEXT[c.status]}</span>
                    </li>
                  );
                })}
              </ul>
            )}
            <div className="lyrics-preview">
              {preview?.status === "found" && (
                <>
                  <div className="lyrics-preview-meta muted">
                    {preview.synced ? "Mit synchronisiertem Text" : "Nur Text, nicht synchronisiert"}
                    {preview.hasExisting && " · ersetzt den vorhandenen Songtext"}
                  </div>
                  <pre className="lyrics-text">{preview.plain}</pre>
                </>
              )}
              {preview?.status === "instrumental" && <p className="muted">Laut LRCLIB ein Instrumental, es gibt keinen Text.</p>}
              {preview?.status === "notFound" && <p className="muted">Kein passender Songtext gefunden (Künstler, Titel und Dauer müssen passen).</p>}
              {preview?.status === "error" && <p className="error">{preview.error}</p>}
            </div>
          </div>
        )}

        {error && <p className="error">{error}</p>}
        <div className="smart-foot">
          <span className="smart-count">
            {saving ? "Schreibe …" : results && replacing > 0 ? `${replacing} vorhandene${replacing === 1 ? "r Text wird" : " Texte werden"} ersetzt` : ""}
          </span>
          <button className={`btn${nothingFound ? " primary" : ""}`} onClick={onCancel} disabled={saving}>
            {nothingFound ? "Schließen" : "Abbrechen"}
          </button>
          {!nothingFound && (
            <button className="btn primary" onClick={save} disabled={saving || chosen.size === 0}>
              {chosen.size > 1 ? `In ${chosen.size} Dateien schreiben` : "In Datei schreiben"}
            </button>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
}
