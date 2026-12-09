import { RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { lang, locale, t } from "../i18n";
import { artistInfo, artistOpenLink, type ArtistInfo } from "../lib/artistInfo";
import { errorText } from "../lib/errors";

const year = (d: string | null) => (d ? d.slice(0, 4) : null);
const regions = new Intl.DisplayNames([locale], { type: "region" });

function lifeSpan(info: ArtistInfo): string | null {
  const b = year(info.begin);
  const e = year(info.end);
  if (b && e) return `${b}–${e}`;
  if (b) return t.artist.since(b);
  return e ? `–${e}` : null;
}

function linkLabel(kind: string, url: string): string {
  const known = (t.artist.links as Record<string, string>)[kind];
  if (known) return known;
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

/** Biography, origin, members and links of an artist (MusicBrainz, Wikipedia, Discogs). */
export function ArtistInfoPanel({ name }: { name: string }) {
  const [info, setInfo] = useState<ArtistInfo | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(false);

  const load = (refresh: boolean) => {
    setLoading(true);
    setError(null);
    return artistInfo(name, lang, refresh).then(
      (i) => setInfo(i),
      (e) => setError(errorText(e)),
    ).finally(() => setLoading(false));
  };

  useEffect(() => {
    let alive = true;
    setInfo(null);
    setExpanded(false);
    setLoading(true);
    setError(null);
    artistInfo(name, lang).then(
      (i) => alive && setInfo(i),
      (e) => alive && setError(errorText(e)),
    ).finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
  }, [name]);

  const open = (url: string) => artistOpenLink(name, url).catch((e) => setError(errorText(e)));
  const refresh = (
    <button className="icon-btn small" onClick={() => load(true)} disabled={loading} title={t.artist.refresh} aria-label={t.artist.refresh}>
      <RefreshCw size={14} className={loading ? "spin" : undefined} />
    </button>
  );

  if (!info) {
    return (
      <div className="artist-info empty">
        <span className="muted small">{loading ? t.artist.loading : error ?? t.artist.none}</span>
        {!loading && refresh}
      </div>
    );
  }
  if (!info.mbid) {
    return (
      <div className="artist-info empty">
        <span className="muted small">{t.artist.none}</span>
        {refresh}
      </div>
    );
  }

  const meta = [
    info.kind ? ((t.artist.kinds as Record<string, string>)[info.kind] ?? info.kind) : null,
    info.country ? (regions.of(info.country) ?? info.country) : info.area,
    lifeSpan(info),
    info.disambiguation,
  ].filter(Boolean);

  return (
    <div className="artist-info">
      {info.image && <img className="artist-image" src={info.image} alt="" />}
      <div className="artist-info-body">
        <div className="artist-meta">
          <span>{meta.join(" · ")}</span>
          {refresh}
        </div>
        {info.genres.length > 0 && (
          <div className="artist-genres">
            {info.genres.map((g) => (
              <span key={g} className="artist-genre">
                {g}
              </span>
            ))}
          </div>
        )}
        {info.bio && (
          <>
            <p className={`artist-bio${expanded ? "" : " clamped"}`}>{info.bio.text}</p>
            <div className="artist-source small muted">
              <button className="link-btn" onClick={() => setExpanded((x) => !x)}>
                {expanded ? t.artist.less : t.artist.more}
              </button>
              {" · "}
              {info.bio.source === "wikipedia" ? t.artist.sourceWikipedia : t.artist.sourceDiscogs}{" "}
              <button className="link-btn" onClick={() => open(info.bio!.url)}>
                {t.artist.readOn(info.bio.source === "wikipedia" ? "Wikipedia" : "Discogs")}
              </button>
            </div>
          </>
        )}
        {info.members.length > 0 && (
          <div className="artist-members small">
            <span className="muted">{t.artist.members}: </span>
            {info.members
              .map((m) => {
                const b = year(m.begin);
                const e = year(m.end);
                return e ? `${m.name} (${b ?? ""}–${e})` : m.name;
              })
              .join(", ")}
          </div>
        )}
        {info.links.length > 0 && (
          <div className="artist-links">
            {info.links.map((l) => (
              <button key={l.url} className="chip" onClick={() => open(l.url)} title={l.url}>
                {linkLabel(l.kind, l.url)}
              </button>
            ))}
          </div>
        )}
        {error && <p className="error small">{error}</p>}
      </div>
    </div>
  );
}
