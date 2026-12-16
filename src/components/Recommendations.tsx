import { ExternalLink, Mic2 } from "lucide-react";
import { useEffect, useState } from "react";
import { lang, t } from "../i18n";
import { useApp } from "../lib/app";
import { artistInfo } from "../lib/artistInfo";
import { errorText } from "../lib/errors";
import { recommendDiscover, recommendLocal, recommendOpenArtist, type LocalRec, type Reason, type SimilarArtist } from "../lib/recommend";
import { AlbumCard } from "./AlbumCard";
import { Carousel } from "./Carousel";

function reasonText(r: Reason): string {
  switch (r.kind) {
    case "genre":
      return t.recommend.reasons.genre(r.value);
    case "style":
      return t.recommend.reasons.style(r.value);
    case "playlists":
      return t.recommend.reasons.playlists(r.value);
    case "together":
      return t.recommend.reasons.together;
  }
}

/**
 * "You might also like" under an album or an artist: albums from the library (computed locally)
 * and similar artists from ListenBrainz.
 */
export function Recommendations({ albumId, artist }: { albumId?: number; artist: string }) {
  const app = useApp();
  const [local, setLocal] = useState<LocalRec[] | null>(null);
  const [similar, setSimilar] = useState<SimilarArtist[] | null>(null);
  const [discoverError, setDiscoverError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    setLocal(null);
    recommendLocal(albumId !== undefined ? { albumId } : { artist }).then((r) => alive && setLocal(r), console.error);
    return () => {
      alive = false;
    };
  }, [albumId, artist]);

  useEffect(() => {
    let alive = true;
    setSimilar(null);
    setDiscoverError(null);
    // The MusicBrainz ID comes from the (cached) artist info.
    artistInfo(artist, lang)
      .then((info) => (info.mbid ? recommendDiscover(info.mbid) : []))
      .then(
        (s) => alive && setSimilar(s),
        (e) => {
          if (!alive) return;
          setSimilar([]);
          setDiscoverError(errorText(e));
        },
      );
    return () => {
      alive = false;
    };
  }, [artist]);

  const hasLocal = (local?.length ?? 0) > 0;
  const hasSimilar = (similar?.length ?? 0) > 0;
  if (local !== null && similar !== null && !hasLocal && !hasSimilar && !discoverError) return null;

  return (
    <section className="recommendations">
      <h2 className="section-title">{t.recommend.title}</h2>

      <h3 className="rec-subtitle">{t.recommend.library}</h3>
      {local === null ? (
        <p className="muted small">{t.libviews.loading}</p>
      ) : hasLocal ? (
        <Carousel className="rec-row">
          {local.map((r) => (
            <div key={r.album.id} className="rec-item">
              <AlbumCard album={r.album} playing={false} onOpen={app.openAlbum} />
              <div className="rec-reason">{reasonText(r.reason)}</div>
            </div>
          ))}
        </Carousel>
      ) : (
        <p className="muted small">{t.recommend.noLocal}</p>
      )}

      <h3 className="rec-subtitle">{t.recommend.discover}</h3>
      {similar === null ? (
        <p className="muted small">{t.libviews.loading}</p>
      ) : hasSimilar ? (
        <div className="rec-artists">
          {similar.map((s) =>
            s.inLibrary ? (
              <button key={s.mbid} className="rec-artist in-library" onClick={() => app.openArtist(s.inLibrary!)} title={t.recommend.inLibrary}>
                <Mic2 size={14} />
                <span className="rec-artist-name">{s.name}</span>
                <span className="rec-badge">{t.recommend.inLibraryShort}</span>
              </button>
            ) : (
              <button key={s.mbid} className="rec-artist" onClick={() => recommendOpenArtist(s.mbid).catch((e) => app.toast(errorText(e)))} title={s.comment ?? t.recommend.openListenBrainz}>
                <span className="rec-artist-name">{s.name}</span>
                <ExternalLink size={12} className="muted" />
              </button>
            ),
          )}
        </div>
      ) : (
        <p className="muted small">{discoverError ?? t.recommend.noSimilar}</p>
      )}
      {hasSimilar && <p className="muted small rec-source">{t.recommend.source}</p>}
    </section>
  );
}
