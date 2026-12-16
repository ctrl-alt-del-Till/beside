import { t } from "../i18n";
import { ImageIcon, Search } from "lucide-react";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { coverApply, coverSearch, type CoverCandidate } from "../lib/coverSearch";
import { errorText } from "../lib/errors";
import { coverUrl } from "../lib/library";
import { getAlbum, type EditResult, type TrackRow } from "../lib/views";

interface Props {
  tracks: TrackRow[];
  onCancel: () => void;
  onDone: (r: EditResult) => void;
}

/**
 * Finds a cover in the Cover Art Archive (via MusicBrainz) for one song or one album. Nothing is
 * written until a release is picked and confirmed; the current cover is shown for comparison.
 */
export function CoverSearchDialog({ tracks, onCancel, onDone }: Props) {
  const ids = tracks.map((r) => r.id);
  const [query, setQuery] = useState(tracks[0]?.album ?? "");
  const [results, setResults] = useState<CoverCandidate[] | null>(null);
  const [searching, setSearching] = useState(true);
  const [broken, setBroken] = useState<Set<string>>(new Set());
  const [chosen, setChosen] = useState<string | null>(null);
  const [current, setCurrent] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const albumId = tracks[0]?.albumId ?? null;
  useEffect(() => {
    if (albumId !== null) getAlbum(albumId).then((a) => setCurrent(a?.cover ?? null), console.error);
  }, [albumId]);

  const run = (q: string | null) => {
    setSearching(true);
    setError(null);
    setChosen(null);
    setBroken(new Set());
    coverSearch(ids, q).then(
      (r) => {
        setResults(r.candidates);
        setQuery(r.album);
        setSearching(false);
      },
      (e) => {
        setError(errorText(e));
        setResults([]);
        setSearching(false);
      },
    );
  };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => run(null), []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !saving && onCancel();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [saving, onCancel]);

  const save = async () => {
    if (!chosen) return;
    setSaving(true);
    setError(null);
    try {
      onDone(await coverApply(chosen, ids));
    } catch (e) {
      setError(errorText(e));
      setSaving(false);
    }
  };

  const shown = results?.filter((c) => !broken.has(c.mbid)) ?? [];
  const many = tracks.length > 1;

  return createPortal(
    <div className="modal-backdrop" onMouseDown={() => !saving && onCancel()}>
      <div className="lyrics-dialog cover-dialog" role="dialog" aria-label={t.coverSearch.label} onMouseDown={(e) => e.stopPropagation()}>
        <div className="smart-head">
          <ImageIcon size={18} className="accent" />
          <h2>{many ? t.coverSearch.titleMany(tracks.length) : t.coverSearch.titleOne(tracks[0].title)}</h2>
        </div>
        <p className="muted tag-hint">{t.coverSearch.source}</p>

        <div className="cover-search-top">
          <div className="cover-current">
            {current ? <img src={coverUrl(current, "l")} alt="" /> : <div className="cover-none">{t.coverSearch.none}</div>}
            <span className="muted">{t.coverSearch.current}</span>
          </div>
          <form
            className="cover-query"
            onSubmit={(e) => {
              e.preventDefault();
              run(query);
            }}
          >
            <input className="picker-input" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t.coverSearch.placeholder} aria-label={t.coverSearch.placeholder} />
            <button className="btn" type="submit" disabled={searching}>
              <Search size={15} /> {t.coverSearch.search}
            </button>
          </form>
        </div>

        {searching && <p className="muted">{t.coverSearch.searching}</p>}
        {!searching && results && shown.length === 0 && !error && <p className="muted">{t.coverSearch.nothing}</p>}
        {!searching && shown.length > 0 && (
          <div className="cover-grid" role="listbox" aria-label={t.coverSearch.results}>
            {shown.map((c) => (
              <button
                key={c.mbid}
                role="option"
                aria-selected={chosen === c.mbid}
                className={`cover-candidate${chosen === c.mbid ? " active" : ""}`}
                onClick={() => setChosen(c.mbid)}
              >
                <img src={c.thumb} alt="" loading="lazy" onError={() => setBroken((b) => new Set(b).add(c.mbid))} />
                <span className="cover-candidate-title">{c.title}</span>
                <span className="cover-candidate-sub">{c.artist}</span>
                <span className="cover-candidate-sub">
                  {[c.date?.slice(0, 4), c.country, c.media, c.trackCount ? t.count.tracks(c.trackCount) : null].filter(Boolean).join(" · ")}
                </span>
              </button>
            ))}
          </div>
        )}

        {error && <p className="error">{error}</p>}
        <div className="smart-foot">
          <span className="smart-count">{saving ? t.coverSearch.writing : chosen && current ? t.coverSearch.replaces : ""}</span>
          <button className="btn" onClick={onCancel} disabled={saving}>
            {t.common.cancel}
          </button>
          <button className="btn primary" onClick={save} disabled={saving || !chosen}>
            {t.coverSearch.write(tracks.length)}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
