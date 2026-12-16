import { Check, Pencil, Play, Plus, Radio, Search, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { lang, t } from "../i18n";
import { useApp } from "../lib/app";
import { errorText } from "../lib/errors";
import { coverUrl } from "../lib/library";
import type { PlayerState } from "../lib/player";
import { radioAdd, radioList, radioPlay, radioRemove, radioRename, radioSearch, stationOf, useStreamTitle, type SearchHit, type Station } from "../lib/radio";

const TAGS = ["pop", "rock", "electronic", "techno", "jazz", "classical", "ambient", "indie", "news", "80s"];

function details(s: Station) {
  return [s.country, s.codec, s.bitrate ? `${s.bitrate} kbps` : null].filter(Boolean).join(" · ");
}

/** Own stations to play with one click, and a search in the radio-browser.info directory. */
export function RadioView({ player }: { player: PlayerState | null }) {
  const app = useApp();
  const [stations, setStations] = useState<Station[] | null>(null);
  const playingStation = stationOf(player?.track ?? null);
  const streamTitle = useStreamTitle(player?.track ?? null);

  const reload = () => radioList().then(setStations, (e) => app.toast(errorText(e)));
  useEffect(() => {
    reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const play = (id: number) => radioPlay(id).catch((e) => app.toast(errorText(e)));

  return (
    <section className="view radio-view">
      <div className="view-head">
        <h1 className="view-title">{t.views.radio.label}</h1>
        {stations && <span className="view-count">{t.radio.count(stations.length)}</span>}
      </div>

      <h2 className="section-title">{t.radio.mine}</h2>
      {stations === null ? (
        <p className="muted small">{t.libviews.loading}</p>
      ) : stations.length === 0 ? (
        <p className="muted">{t.radio.none}</p>
      ) : (
        <div className="station-grid">
          {stations.map((s) => (
            <StationCard
              key={s.id}
              station={s}
              playing={s.id === playingStation}
              streamTitle={s.id === playingStation ? streamTitle : null}
              onPlay={() => play(s.id)}
              onRemove={() =>
                radioRemove(s.id).then(() => {
                  reload();
                  app.toast(t.radio.removed(s.name));
                })
              }
              onRename={(name) => radioRename(s.id, name).then(reload, (e) => app.toast(errorText(e)))}
            />
          ))}
        </div>
      )}

      <DirectorySearch
        known={new Set((stations ?? []).map((s) => s.uuid).filter((u): u is string => !!u))}
        onAdded={(s, playNow) => {
          reload();
          if (playNow) play(s.id);
          else app.toast(t.radio.added(s.name));
        }}
      />
      <AddByUrl
        onAdded={(s) => {
          reload();
          app.toast(t.radio.added(s.name));
        }}
      />
      <p className="muted small rec-source">{t.radio.source}</p>
    </section>
  );
}

function StationCard({
  station: s,
  playing,
  streamTitle,
  onPlay,
  onRemove,
  onRename,
}: {
  station: Station;
  playing: boolean;
  streamTitle: string | null;
  onPlay: () => void;
  onRemove: () => void;
  onRename: (name: string) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState(s.name);
  return (
    <article className={`station-card${playing ? " playing" : ""}`}>
      <button className="station-art" onClick={onPlay} aria-label={t.radio.play(s.name)} title={t.radio.play(s.name)}>
        {s.logo ? <img src={coverUrl(s.logo, "l")} alt="" draggable={false} /> : <Radio size={36} />}
        <span className="station-play">
          <Play size={20} fill="currentColor" />
        </span>
        {playing && <span className="station-live">{t.radio.live}</span>}
      </button>
      {editing ? (
        <form
          className="station-rename"
          onSubmit={(e) => {
            e.preventDefault();
            setEditing(false);
            if (name.trim() && name.trim() !== s.name) onRename(name.trim());
          }}
        >
          <input autoFocus value={name} onChange={(e) => setName(e.target.value)} onBlur={() => setEditing(false)} onKeyDown={(e) => e.key === "Escape" && setEditing(false)} aria-label={t.radio.rename} />
        </form>
      ) : (
        <div className="station-name" title={s.name}>
          {s.name}
        </div>
      )}
      <div className="station-sub" title={playing && streamTitle ? streamTitle : (s.tags ?? undefined)}>
        {playing && streamTitle ? streamTitle : s.tags || details(s)}
      </div>
      <div className="station-actions">
        <button className="icon-btn small" onClick={() => { setName(s.name); setEditing(true); }} aria-label={t.radio.rename} title={t.radio.rename}>
          <Pencil size={13} />
        </button>
        <button className="icon-btn small" onClick={onRemove} aria-label={t.radio.remove} title={t.radio.remove}>
          <Trash2 size={13} />
        </button>
      </div>
    </article>
  );
}

function DirectorySearch({ known, onAdded }: { known: Set<string>; onAdded: (s: Station, playNow: boolean) => void }) {
  const [query, setQuery] = useState("");
  const [tag, setTag] = useState<string | null>(null);
  const [localOnly, setLocalOnly] = useState(false);
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const country = lang === "de" ? "DE" : null;

  const run = (q: string, tg: string | null, local: boolean) => {
    if (!q.trim() && !tg) {
      setHits(null);
      return;
    }
    setBusy(true);
    setError(null);
    radioSearch(q, tg, local ? country : null).then(
      (r) => {
        setHits(r);
        setBusy(false);
      },
      (e) => {
        setError(errorText(e));
        setBusy(false);
      },
    );
  };

  const add = async (h: SearchHit, playNow: boolean) => {
    try {
      const s = await radioAdd(h, h.favicon);
      onAdded(s, playNow);
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <>
      <h2 className="section-title radio-find">{t.radio.find}</h2>
      <form
        className="radio-search"
        onSubmit={(e) => {
          e.preventDefault();
          run(query, tag, localOnly);
        }}
      >
        <label className="radio-search-field">
          <Search size={15} />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t.radio.placeholder} aria-label={t.radio.placeholder} />
        </label>
        <button className="btn" type="submit" disabled={busy}>
          {t.radio.search}
        </button>
      </form>
      <div className="radio-tags">
        {TAGS.map((tg) => (
          <button
            key={tg}
            className={`radio-tag${tag === tg ? " active" : ""}`}
            aria-pressed={tag === tg}
            onClick={() => {
              const next = tag === tg ? null : tg;
              setTag(next);
              run(query, next, localOnly);
            }}
          >
            {tg}
          </button>
        ))}
        {country && (
          <button
            className={`radio-tag${localOnly ? " active" : ""}`}
            aria-pressed={localOnly}
            onClick={() => {
              setLocalOnly(!localOnly);
              run(query, tag, !localOnly);
            }}
          >
            {t.radio.onlyCountry}
          </button>
        )}
      </div>
      {busy && <p className="muted small">{t.radio.searching}</p>}
      {error && <p className="error">{error}</p>}
      {!busy && hits && hits.length === 0 && <p className="muted">{t.radio.nothing}</p>}
      {!busy && hits && hits.length > 0 && (
        <ul className="radio-results">
          {hits.map((h) => {
            const have = !!h.uuid && known.has(h.uuid);
            return (
              <li key={h.uuid ?? h.url} className={`radio-result${h.supported ? "" : " unsupported"}`}>
                <div className="radio-result-text">
                  <span className="radio-result-name">{h.name}</span>
                  <span className="radio-result-sub">
                    {[details(h), h.tags].filter(Boolean).join(" · ")}
                    {!h.supported && <span className="radio-unsupported"> · {t.radio.unsupported}</span>}
                  </span>
                </div>
                {have ? (
                  <span className="radio-have">
                    <Check size={14} /> {t.radio.have}
                  </span>
                ) : (
                  <div className="radio-result-actions">
                    <button className="icon-btn small" disabled={!h.supported} onClick={() => add(h, true)} aria-label={t.radio.addPlay(h.name)} title={t.radio.addPlay(h.name)}>
                      <Play size={14} />
                    </button>
                    <button className="btn radio-add" disabled={!h.supported} onClick={() => add(h, false)}>
                      <Plus size={14} /> {t.radio.add}
                    </button>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </>
  );
}

function AddByUrl({ onAdded }: { onAdded: (s: Station) => void }) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [error, setError] = useState<string | null>(null);
  if (!open)
    return (
      <button className="link-btn radio-custom-toggle" onClick={() => setOpen(true)}>
        {t.radio.custom}
      </button>
    );
  return (
    <form
      className="radio-custom"
      onSubmit={async (e) => {
        e.preventDefault();
        setError(null);
        try {
          const s = await radioAdd({ name, url, uuid: null, homepage: null, country: null, tags: null, codec: null, bitrate: null }, null);
          setName("");
          setUrl("");
          setOpen(false);
          onAdded(s);
        } catch (err) {
          setError(errorText(err));
        }
      }}
    >
      <input className="picker-input" value={name} onChange={(e) => setName(e.target.value)} placeholder={t.radio.customName} aria-label={t.radio.customName} />
      <input className="picker-input" value={url} onChange={(e) => setUrl(e.target.value)} placeholder={t.radio.customUrl} aria-label={t.radio.customUrl} />
      <button className="btn primary" type="submit">
        {t.radio.add}
      </button>
      <button className="btn" type="button" onClick={() => setOpen(false)}>
        {t.common.cancel}
      </button>
      {error && <p className="error">{error}</p>}
    </form>
  );
}
