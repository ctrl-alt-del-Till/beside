import { t } from "../i18n";
import { ImageIcon, Search } from "lucide-react";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { candidateKey, coverApply, coverSearch, type CoverCandidate } from "../lib/coverSearch";
import { errorText } from "../lib/errors";
import { coverUrl } from "../lib/library";
import { getAlbum, type EditResult, type TrackRow } from "../lib/views";
import { modalRoot } from "../lib/modal";

interface Props {
  tracks: TrackRow[];
  onCancel: () => void;
  onDone: (r: EditResult) => void;
}

/**
 * Finds a cover in the Cover Art Archive (via MusicBrainz) and, with a token, on Discogs, for one song or one album. Nothing is
 * written until a release is picked and confirmed; the current cover is shown for comparison.
 */
export function CoverSearchDialog({ tracks, onCancel, onDone }: Props) {
  const ids = tracks.map((r) => r.id);
  const [query, setQuery] = useState(tracks[0]?.album ?? "");
  const [results, setResults] = useState<CoverCandidate[] | null>(null);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [discogs, setDiscogs] = useState(true);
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
    setWarnings([]);
    coverSearch(ids, q).then(
      (r) => {
        setResults(r.candidates);
        setWarnings(r.warnings);
        setDiscogs(r.discogs);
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
    const pick = results?.find((c) => candidateKey(c) === chosen);
    if (!pick) return;
    setSaving(true);
    setError(null);
    try {
      onDone(await coverApply(pick, ids));
    } catch (e) {
      setError(errorText(e));
      setSaving(false);
    }
  };

  const shown = results?.filter((c) => !broken.has(candidateKey(c))) ?? [];
  const many = tracks.length > 1;

  return createPortal(
    <div className="modal-backdrop" onMouseDown={() => !saving && onCancel()}>
      <div className="lyrics-dialog cover-dialog" role="dialog" aria-label={t.coverSearch.label} onMouseDown={(e) => e.stopPropagation()}>
        <div className="smart-head">
          <ImageIcon size={18} className="accent" />
          <h2>{many ? t.coverSearch.titleMany(tracks.length) : t.coverSearch.titleOne(tracks[0].title)}</h2>
        </div>
        <p className="muted tag-hint">
          {discogs ? t.coverSearch.source : t.coverSearch.sourceNoDiscogs}
        </p>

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
        {!searching &&
          warnings.map((w) => (
            <p key={w} className="muted tag-hint">
              {errorText(w)}
            </p>
          ))}
        {!searching && results && shown.length === 0 && !error && <p className="muted">{t.coverSearch.nothing}</p>}
        {!searching && shown.length > 0 && (
          <div className="cover-grid" role="listbox" aria-label={t.coverSearch.results}>
            {shown.map((c) => {
              const key = candidateKey(c);
              return (
              <button
                key={key}
                role="option"
                aria-selected={chosen === key}
                className={`cover-candidate${chosen === key ? " active" : ""}`}
                onClick={() => setChosen(key)}
              >
                <span className="cover-candidate-art">
                  <img src={c.thumb} alt="" loading="lazy" onError={() => setBroken((b) => new Set(b).add(key))} />
                  <span className={`cover-source ${c.source}`}>{t.coverSearch.sources[c.source]}</span>
                </span>
                <span className="cover-candidate-title">{c.title}</span>
                <span className="cover-candidate-sub">{c.artist}</span>
                <span className="cover-candidate-sub">
                  {[c.date?.slice(0, 4), c.country, c.media, c.trackCount ? t.count.tracks(c.trackCount) : null].filter(Boolean).join(" · ")}
                </span>
                {/* Everything in full while hovered or focused (the tile cuts long titles). */}
                <span className="cover-candidate-full" aria-hidden="true">
                  <span className="cover-candidate-title">{c.title}</span>
                  <span className="cover-candidate-sub">{c.artist}</span>
                  {c.date && <span className="cover-candidate-sub">{c.date}</span>}
                  {(c.country || c.media) && <span className="cover-candidate-sub">{[c.country, c.media].filter(Boolean).join(" · ")}</span>}
                  {c.trackCount && <span className="cover-candidate-sub">{t.count.tracks(c.trackCount)}</span>}
                  <span className="cover-candidate-sub">{t.coverSearch.sources[c.source]}</span>
                </span>
              </button>
              );
            })}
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
    modalRoot(),
  );
}
