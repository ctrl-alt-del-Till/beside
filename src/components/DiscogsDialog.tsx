import { ArrowLeft, Disc3, Search } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { t } from "../i18n";
import {
  discogsApply,
  discogsProposal,
  discogsSearch,
  type DiscogsField,
  type Proposal,
  type SearchResult,
} from "../lib/discogs";
import { errorText } from "../lib/errors";
import type { EditResult, TagChanges, TrackRow } from "../lib/views";
import { modalRoot } from "../lib/modal";

interface Props {
  tracks: TrackRow[];
  onDone: (result: EditResult) => void;
  onCancel: () => void;
}

/** Shown once for the whole selection (same new value for every file). */
const ALBUM_FIELDS: DiscogsField[] = ["album", "albumArtist", "year", "genre", "comment", "label", "catalogNumber", "country"];
/** Shown per file. */
const TRACK_FIELDS: DiscogsField[] = ["title", "artist", "trackNo", "discNo"];

type Phase = "searching" | "hits" | "loading" | "compare";

const key = (trackId: number, field: DiscogsField) => `${trackId}:${field}`;

/** Import tags from Discogs: pick a release, compare old and new, then write. */
export function DiscogsDialog({ tracks, onDone, onCancel }: Props) {
  const ids = useMemo(() => tracks.map((tr) => tr.id), [tracks]);
  const byId = useMemo(() => new Map(tracks.map((tr) => [tr.id, tr])), [tracks]);
  const [phase, setPhase] = useState<Phase>("searching");
  const [search, setSearch] = useState<SearchResult | null>(null);
  const [query, setQuery] = useState("");
  const [proposal, setProposal] = useState<Proposal | null>(null);
  const [fromFile, setFromFile] = useState(false);
  const [albumOn, setAlbumOn] = useState<Set<DiscogsField>>(new Set());
  const [trackOn, setTrackOn] = useState<Set<string>>(new Set());
  const [cover, setCover] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = async (releaseId: number) => {
    setPhase("loading");
    setError(null);
    try {
      const p = await discogsProposal(releaseId, ids);
      setProposal(p);
      // Preselect: fields that are empty now (the comment only gains styles, so it is preselected too).
      const album = new Set<DiscogsField>();
      for (const f of ALBUM_FIELDS) {
        const changes = p.tracks.flatMap((tp) => tp.changes.filter((c) => c.field === f));
        if (changes.length && (f === "comment" || changes.every((c) => c.current === ""))) album.add(f);
      }
      const perTrack = new Set<string>();
      for (const tp of p.tracks) for (const c of tp.changes) if (TRACK_FIELDS.includes(c.field) && c.current === "") perTrack.add(key(tp.trackId, c.field));
      setAlbumOn(album);
      setTrackOn(perTrack);
      setCover(!p.hasCover && !!p.release.coverUrl);
      setPhase("compare");
    } catch (e) {
      setError(errorText(e));
      setPhase(search ? "hits" : "searching");
    }
  };

  const runSearch = async (q: string | null) => {
    setPhase("searching");
    setError(null);
    try {
      const r = await discogsSearch(ids, q);
      setSearch(r);
      setQuery(r.query);
      if (q === null && r.releaseId) {
        setFromFile(true);
        await load(r.releaseId);
      } else {
        setPhase("hits");
      }
    } catch (e) {
      setError(errorText(e));
      setPhase("hits");
    }
  };

  useEffect(() => {
    runSearch(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !saving && onCancel();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [saving, onCancel]);

  const items = useMemo(() => {
    if (!proposal) return [];
    return proposal.tracks
      .map((tp) => {
        const changes: Partial<TagChanges> = {};
        for (const c of tp.changes) {
          const on = ALBUM_FIELDS.includes(c.field) ? albumOn.has(c.field) : trackOn.has(key(tp.trackId, c.field));
          if (on) changes[c.field] = c.new;
        }
        return { trackId: tp.trackId, changes };
      })
      .filter((it) => cover || Object.keys(it.changes).length > 0);
  }, [proposal, albumOn, trackOn, cover]);

  const save = async () => {
    if (!proposal) return;
    setSaving(true);
    setError(null);
    try {
      onDone(await discogsApply(items, cover ? proposal.release.coverUrl : null));
    } catch (e) {
      setError(errorText(e));
      setSaving(false);
    }
  };

  const toggleAlbum = (f: DiscogsField) =>
    setAlbumOn((s) => {
      const n = new Set(s);
      if (n.has(f)) n.delete(f);
      else n.add(f);
      return n;
    });
  const toggleTrack = (k: string) =>
    setTrackOn((s) => {
      const n = new Set(s);
      if (n.has(k)) n.delete(k);
      else n.add(k);
      return n;
    });
  const toggleTrackField = (f: DiscogsField, on: boolean) =>
    setTrackOn((s) => {
      const n = new Set(s);
      for (const tp of proposal?.tracks ?? []) {
        if (!tp.changes.some((c) => c.field === f)) continue;
        if (on) n.add(key(tp.trackId, f));
        else n.delete(key(tp.trackId, f));
      }
      return n;
    });

  const r = proposal?.release;
  const albumRows = proposal
    ? ALBUM_FIELDS.map((f) => {
        const changes = proposal.tracks.flatMap((tp) => tp.changes.filter((c) => c.field === f));
        if (!changes.length) return null;
        const currents = [...new Set(changes.map((c) => c.current))];
        const current = currents.length > 1 ? t.tags.mixed : currents[0] || "–";
        const added = r ? r.styles.filter((s) => s !== r.styles[0]) : [];
        const shown = f === "comment" ? t.discogs.appendStyles(added.join("; ")) : changes[0].new;
        return { f, current, shown, count: changes.length };
      }).filter((x) => x !== null)
    : [];
  const trackFields = proposal ? TRACK_FIELDS.filter((f) => proposal.tracks.some((tp) => tp.changes.some((c) => c.field === f))) : [];
  const unmatched = proposal?.tracks.filter((tp) => tp.matched === null).length ?? 0;

  return createPortal(
    <div className="modal-backdrop" onMouseDown={() => !saving && onCancel()}>
      <div className="lyrics-dialog discogs-dialog" role="dialog" aria-label={t.discogs.dialogLabel} onMouseDown={(e) => e.stopPropagation()}>
        <div className="smart-head">
          <Disc3 size={18} className="accent" />
          <h2>{t.discogs.title(tracks.length === 1 ? tracks[0].title : t.count.tracks(tracks.length))}</h2>
        </div>

        {(phase === "searching" || phase === "loading") && <p className="muted">{phase === "searching" ? t.discogs.searching : t.discogs.loading}</p>}

        {phase === "hits" && (
          <>
            <form
              className="discogs-search"
              onSubmit={(e) => {
                e.preventDefault();
                runSearch(query);
              }}
            >
              <input className="picker-input" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t.discogs.queryPlaceholder} autoFocus />
              <button className="btn" type="submit">
                <Search size={16} /> {t.discogs.search}
              </button>
            </form>
            {search && search.hits.length === 0 && !error && <p className="muted">{t.discogs.noHits}</p>}
            <ul className="discogs-hits">
              {search?.hits.map((h) => (
                <li key={h.id}>
                  <button className="discogs-hit" onClick={() => load(h.id)}>
                    {h.thumb ? <img src={h.thumb} alt="" /> : <span className="discogs-thumb-empty" />}
                    <span className="discogs-hit-text">
                      <span className="discogs-hit-title">{h.title}</span>
                      <span className="muted">{[h.year, h.label, h.catno, h.country, h.format].filter(Boolean).join(" · ")}</span>
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          </>
        )}

        {phase === "compare" && proposal && r && (
          <div className="discogs-compare">
            <div className="discogs-release">
              {r.thumb ? <img src={r.thumb} alt="" /> : <span className="discogs-thumb-empty" />}
              <div>
                <div className="discogs-hit-title">
                  {r.artist} – {r.title}
                </div>
                <div className="muted">{[r.year, r.label, r.catno, r.country].filter(Boolean).join(" · ")}</div>
                {fromFile && <div className="muted small">{t.discogs.fromFile}</div>}
              </div>
              <button className="btn push-right" onClick={() => (search?.hits.length ? setPhase("hits") : runSearch(query || null))} disabled={saving}>
                <ArrowLeft size={16} /> {t.discogs.otherRelease}
              </button>
            </div>

            {r.coverUrl && (
              <label className="smart-check">
                <input type="checkbox" checked={cover} onChange={(e) => setCover(e.target.checked)} />
                {proposal.hasCover ? t.discogs.coverReplace : t.discogs.coverAdd}
              </label>
            )}

            {albumRows.length > 0 && (
              <table className="discogs-table">
                <thead>
                  <tr>
                    <th />
                    <th>{t.discogs.field}</th>
                    <th>{t.discogs.current}</th>
                    <th>{t.discogs.new}</th>
                  </tr>
                </thead>
                <tbody>
                  {albumRows.map((row) => (
                    <tr key={row.f} className={albumOn.has(row.f) ? "on" : ""} onClick={() => toggleAlbum(row.f)}>
                      <td>
                        <input type="checkbox" checked={albumOn.has(row.f)} onChange={() => toggleAlbum(row.f)} onClick={(e) => e.stopPropagation()} />
                      </td>
                      <td>{t.discogs.fields[row.f]}</td>
                      <td className="muted">{row.current}</td>
                      <td>{row.shown}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}

            {trackFields.length > 0 && (
              <>
                <div className="discogs-track-toggles">
                  <span className="muted">{t.discogs.perTrack}</span>
                  {trackFields.map((f) => {
                    const all = proposal.tracks.filter((tp) => tp.changes.some((c) => c.field === f));
                    const on = all.every((tp) => trackOn.has(key(tp.trackId, f)));
                    return (
                      <label key={f} className="smart-check">
                        <input type="checkbox" checked={on} onChange={(e) => toggleTrackField(f, e.target.checked)} />
                        {t.discogs.fields[f]} ({all.length})
                      </label>
                    );
                  })}
                </div>
                <ul className="discogs-tracks">
                  {proposal.tracks.map((tp) => {
                    const file = byId.get(tp.trackId);
                    const rt = tp.matched !== null ? r.tracks[tp.matched] : null;
                    const changes = tp.changes.filter((c) => TRACK_FIELDS.includes(c.field));
                    return (
                      <li key={tp.trackId}>
                        <div className="discogs-track-head">
                          <span>{file?.title}</span>
                          <span className="muted">{rt ? `← ${rt.position} ${rt.title}` : t.discogs.noMatch}</span>
                        </div>
                        {changes.map((c) => (
                          <label key={c.field} className="discogs-change">
                            <input type="checkbox" checked={trackOn.has(key(tp.trackId, c.field))} onChange={() => toggleTrack(key(tp.trackId, c.field))} />
                            <span className="muted">{t.discogs.fields[c.field]}:</span> <span className="discogs-old">{c.current || "–"}</span> → {c.new}
                          </label>
                        ))}
                      </li>
                    );
                  })}
                </ul>
              </>
            )}

            {albumRows.length === 0 && trackFields.length === 0 && !r.coverUrl && <p className="muted">{t.discogs.nothingToChange}</p>}
            {unmatched > 0 && <p className="muted small">{t.discogs.unmatched(unmatched)}</p>}
          </div>
        )}

        {error && <p className="error">{error}</p>}
        <div className="smart-foot">
          <span className="smart-count">{saving ? t.lyrics.writing : phase === "compare" ? t.discogs.filesChanging(items.length) : ""}</span>
          <button className="btn" onClick={onCancel} disabled={saving}>
            {phase === "compare" ? t.common.cancel : t.common.close}
          </button>
          {phase === "compare" && (
            <button className="btn primary" onClick={save} disabled={saving || items.length === 0}>
              {t.lyrics.write(items.length)}
            </button>
          )}
        </div>
      </div>
    </div>,
    modalRoot(),
  );
}
