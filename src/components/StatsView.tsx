import { locale, t } from "../i18n";
import { Disc3, ListPlus, Mic2, Music, Play } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { useApp } from "../lib/app";
import { coverUrl, formatCount } from "../lib/library";
import { playTracks } from "../lib/player";
import { addToPlaylist, createPlaylist } from "../lib/playlists";
import { fillTimeline, statsLibrary, statsListening, type LibraryStats, type ListeningStats, type Period, type Point } from "../lib/stats";
import { formatLongDuration, type TrackRow } from "../lib/views";
import { errorText } from "../lib/errors";

type PeriodId = "week" | "month" | "year" | "all" | `y${number}`;

const thisYear = new Date().getFullYear();

function toPeriod(id: PeriodId): Period {
  switch (id) {
    case "week":
      return { kind: "days", days: 7 };
    case "month":
      return { kind: "days", days: 30 };
    case "year":
      return { kind: "year", year: thisYear };
    case "all":
      return { kind: "all" };
    default:
      return { kind: "year", year: Number(id.slice(1)) };
  }
}

/** Review chips are "y2025"; "year" is this year. */
const reviewYear = (id: PeriodId) => (/^y\d+$/.test(id) ? Number(id.slice(1)) : null);

const periodLabel = (id: PeriodId) => {
  const year = reviewYear(id);
  return year !== null ? t.stats.review(year) : t.stats.periods[id as "week" | "month" | "year" | "all"];
};

/** "12 Std. 5 Min" up to a day, then "3 T. 4 Std.". */
function listenTime(ms: number): string {
  const h = Math.floor(ms / 3_600_000);
  return h >= 24 ? t.stats.days(Math.floor(h / 24), h % 24) : formatLongDuration(ms);
}

const nf1 = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
const pct = (part: number, whole: number) => (whole ? `${nf1.format((part / whole) * 100)} %` : "–");

function bytes(n: number): string {
  const gb = n / 1024 ** 3;
  return gb >= 1 ? `${nf1.format(gb)} GB` : `${nf1.format(n / 1024 ** 2)} MB`;
}

/** Listening statistics for a period, library figures and tracks worth hearing again. */
export function StatsView({ revision }: { revision: number }) {
  const [periodId, setPeriodId] = useState<PeriodId>("month");
  const [stats, setStats] = useState<ListeningStats | null>(null);
  const [lib, setLib] = useState<{ library: LibraryStats; rediscover: TrackRow[] } | null>(null);

  useEffect(() => {
    statsListening(toPeriod(periodId)).then(setStats, console.error);
  }, [periodId, revision]);
  useEffect(() => {
    statsLibrary().then(setLib, console.error);
  }, [revision]);

  const reviewYears = (stats?.years ?? []).filter((y) => y < thisYear);
  const periods: PeriodId[] = ["week", "month", "year", "all", ...reviewYears.map((y) => `y${y}` as PeriodId)];

  return (
    <section className="view stats-view">
      <div className="view-head">
        <h1 className="view-title">{t.views.stats.label}</h1>
      </div>
      <div className="filter-chips stats-periods" role="radiogroup" aria-label={t.views.stats.label}>
        {periods.map((id) => (
          <span key={id} className={`chip${periodId === id ? " active" : ""}`}>
            <button className="chip-main" role="radio" aria-checked={periodId === id} onClick={() => setPeriodId(id)}>
              {periodLabel(id)}
            </button>
          </span>
        ))}
      </div>

      {stats && <Listening stats={stats} periodName={periodLabel(periodId)} />}
      {lib && <LibrarySection lib={lib.library} />}
      {lib && lib.rediscover.length > 0 && (
        <>
          <h2 className="section-title">{t.stats.rediscover}</h2>
          <p className="muted stats-hint">{t.stats.rediscoverHint}</p>
          <TrackRanking tracks={lib.rediscover.map((track) => ({ track, plays: track.playCount, cover: null }))} />
        </>
      )}
    </section>
  );
}

function Listening({ stats, periodName }: { stats: ListeningStats; periodName: string }) {
  const app = useApp();
  const { totals, previous } = stats;
  const since = stats.historySince ? new Date(stats.historySince * 1000).toLocaleDateString(locale) : null;

  const saveTop = async () => {
    try {
      const name = t.stats.playlistName(periodName);
      const id = await createPlaylist(name);
      await addToPlaylist(id, stats.topTracks.map((x) => x.track.id), false);
      app.refreshPlaylists();
      app.toast(t.stats.saved(name));
    } catch (e) {
      app.toast(errorText(e));
    }
  };

  return (
    <>
      <p className="muted stats-hint">{since ? t.stats.historySince(since) : t.stats.noHistory}</p>
      <div className="stat-tiles">
        <Tile label={t.stats.listenTime} value={listenTime(totals.listenMs)} now={totals.listenMs} before={previous?.listenMs} />
        <Tile label={t.stats.plays} value={formatCount(totals.plays)} now={totals.plays} before={previous?.plays} />
        <Tile label={t.stats.tracks} value={formatCount(totals.tracks)} now={totals.tracks} before={previous?.tracks} />
        <Tile label={t.stats.artists} value={formatCount(totals.artists)} now={totals.artists} before={previous?.artists} />
        <Tile label={t.stats.albums} value={formatCount(totals.albums)} now={totals.albums} before={previous?.albums} />
      </div>

      {totals.plays === 0 ? (
        stats.historySince && <p className="muted">{t.stats.noPlays}</p>
      ) : (
        <>
          <h2 className="section-title">{t.stats.timeline}</h2>
          <Timeline points={fillTimeline(stats.timeline, stats.bucket, stats.from, stats.to)} bucket={stats.bucket} />

          <div className="stats-columns">
            <div>
              <h2 className="section-title">{t.stats.topArtists}</h2>
              <ol className="stat-rank">
                {stats.topArtists.map((a) => (
                  <li key={a.name}>
                    <button className="stat-rank-row" onClick={() => app.openArtist(a.name)}>
                      <Thumb cover={a.cover} round fallback={<Mic2 size={16} />} />
                      <span className="stat-rank-text">
                        <span className="stat-rank-title">{a.name}</span>
                        <span className="muted">{t.stats.playsCount(a.plays)} · {listenTime(a.listenMs)}</span>
                      </span>
                    </button>
                  </li>
                ))}
              </ol>
            </div>
            <div>
              <h2 className="section-title">{t.stats.genres}</h2>
              <Bars items={stats.genres.map((g) => ({ label: g.genre, value: g.plays }))} total={totals.plays} />
            </div>
          </div>

          <h2 className="section-title">{t.stats.topAlbums}</h2>
          <div className="stat-albums">
            {stats.topAlbums.map((a) => (
              <button key={a.id} className="stat-album" onClick={() => app.openAlbum(a.id)} title={`${a.title} · ${a.artist}`}>
                <Thumb cover={a.cover} large fallback={<Disc3 size={40} strokeWidth={1} />} />
                <span className="stat-rank-title">{a.title}</span>
                <span className="muted">{a.artist}</span>
                <span className="muted">{t.stats.playsCount(a.plays)}</span>
              </button>
            ))}
          </div>

          <div className="section-head">
            <h2 className="section-title">{t.stats.topTracks}</h2>
            <button className="btn" onClick={() => playTracks(stats.topTracks.map((x) => x.track.id), 0)}>
              <Play size={14} /> {t.stats.playAll}
            </button>
            <button className="btn" onClick={saveTop}>
              <ListPlus size={14} /> {t.stats.saveAsPlaylist}
            </button>
          </div>
          <TrackRanking tracks={stats.topTracks} />

          <h2 className="section-title">{t.stats.heatmap}</h2>
          <Heatmap cells={stats.heatmap} />
        </>
      )}
    </>
  );
}

function Tile({ label, value, now, before }: { label: string; value: string; now: number; before?: number }) {
  let change: string | null = null;
  if (before !== undefined && before > 0) {
    const p = Math.round(((now - before) / before) * 100);
    change = t.stats.vsPrevious(`${p > 0 ? "+" : p < 0 ? "−" : "±"}${Math.abs(p)} %`);
  }
  return (
    <div className="stat-tile">
      <span className="stat-tile-label">{label}</span>
      <span className="stat-tile-value">{value}</span>
      {change && <span className="muted stat-tile-change">{change}</span>}
    </div>
  );
}

function Thumb({ cover, fallback, round, large }: { cover: string | null; fallback: React.ReactNode; round?: boolean; large?: boolean }) {
  return (
    <span className={`stat-thumb${round ? " round" : ""}${large ? " large" : ""}`}>
      {cover ? <img src={coverUrl(cover, large ? "l" : "s")} alt="" loading="lazy" draggable={false} /> : fallback}
    </span>
  );
}

function TrackRanking({ tracks }: { tracks: { track: TrackRow; plays: number; cover: string | null }[] }) {
  const ids = tracks.map((x) => x.track.id);
  return (
    <ol className="stat-rank tracks">
      {tracks.map((x, i) => (
        <li key={x.track.id}>
          <button className="stat-rank-row" onClick={() => playTracks(ids, i)}>
            <span className="stat-rank-no">{i + 1}</span>
            <Thumb cover={x.cover} fallback={<Music size={14} />} />
            <span className="stat-rank-text">
              <span className="stat-rank-title">{x.track.title}</span>
              <span className="muted">
                {x.track.artist} · {x.track.album}
              </span>
            </span>
            <span className="muted stat-rank-plays">{t.stats.playsCount(x.plays)}</span>
          </button>
        </li>
      ))}
    </ol>
  );
}

/** Horizontal bars with the share of the total. */
function Bars({ items, total }: { items: { label: string; value: number }[]; total: number }) {
  const max = Math.max(1, ...items.map((i) => i.value));
  return (
    <ul className="stat-bars">
      {items.map((i) => (
        <li key={i.label}>
          <span className="stat-bar-label">{i.label}</span>
          <span className="stat-bar-track">
            <span className="stat-bar-fill" style={{ width: `${(i.value / max) * 100}%` }} />
          </span>
          <span className="muted stat-bar-value">{pct(i.value, total)}</span>
        </li>
      ))}
    </ul>
  );
}

function bucketLabel(key: string, bucket: "day" | "month", long = false): string {
  const [y, m, d] = key.split("-").map(Number);
  const date = new Date(y, m - 1, d || 1);
  return bucket === "day"
    ? date.toLocaleDateString(locale, long ? { weekday: "short", day: "numeric", month: "short" } : { day: "numeric", month: "numeric" })
    : date.toLocaleDateString(locale, { month: long ? "long" : "short", year: long || m === 1 ? "numeric" : undefined });
}

/** Listening time per bucket as columns (SVG). */
function Timeline({ points, bucket, tip }: { points: Point[]; bucket: "day" | "month"; tip?: (p: Point) => string }) {
  const max = Math.max(1, ...points.map((p) => p.listenMs));
  const w = 1000;
  const h = 160;
  const step = w / Math.max(points.length, 1);
  const labelEvery = Math.ceil(points.length / 12);
  return (
    <div className="stat-timeline">
      <svg viewBox={`0 0 ${w} ${h + 22}`} role="img" aria-label={t.stats.timeline}>
        {points.map((p, i) => {
          const bh = (p.listenMs / max) * h;
          return (
            <g key={p.key}>
              <rect className="stat-col" x={i * step + step * 0.15} y={h - bh} width={step * 0.7} height={Math.max(bh, p.listenMs ? 1 : 0)}>
                <title>{`${bucketLabel(p.key, bucket, true)}: ${tip ? tip(p) : `${listenTime(p.listenMs)} · ${t.stats.playsCount(p.plays)}`}`}</title>
              </rect>
              {i % labelEvery === 0 && (
                <text className="stat-axis" x={i * step + step / 2} y={h + 16} textAnchor="middle">
                  {bucketLabel(p.key, bucket)}
                </text>
              )}
            </g>
          );
        })}
      </svg>
    </div>
  );
}

/** Weekday × hour grid, shaded by plays. Monday first. */
function Heatmap({ cells }: { cells: number[][] }) {
  const max = Math.max(1, ...cells.flat());
  const order = [1, 2, 3, 4, 5, 6, 0];
  return (
    <div className="stat-heatmap" role="img" aria-label={t.stats.heatmap}>
      <span />
      {Array.from({ length: 24 }, (_, h) => (
        <span key={h} className="stat-axis">
          {h % 3 === 0 ? h : ""}
        </span>
      ))}
      {order.map((d) => (
        <HeatRow key={d} day={t.stats.weekdays[d]} values={cells[d] ?? []} max={max} />
      ))}
    </div>
  );
}

function HeatRow({ day, values, max }: { day: string; values: number[]; max: number }) {
  return (
    <>
      <span className="stat-axis">{day}</span>
      {Array.from({ length: 24 }, (_, h) => {
        const n = values[h] ?? 0;
        return (
          <span
            key={h}
            className="stat-heat"
            style={{ opacity: n ? 0.15 + 0.85 * (n / max) : 0.06 }}
            title={t.stats.heatmapCell(day, h, n)}
          />
        );
      })}
    </>
  );
}

function LibrarySection({ lib }: { lib: LibraryStats }) {
  const rated = lib.ratings.slice(1).reduce((a, b) => a + b, 0);
  const added = useMemo(() => {
    const now = new Date();
    const from = new Date(now.getFullYear(), now.getMonth() - 11, 1).getTime() / 1000;
    return fillTimeline(lib.added, "month", from, now.getTime() / 1000);
  }, [lib.added]);
  return (
    <>
      <h2 className="section-title">{t.stats.library}</h2>
      <div className="stat-tiles">
        <Tile label={t.stats.tracks} value={formatCount(lib.tracks)} now={0} />
        <Tile label={t.stats.albums} value={formatCount(lib.albums)} now={0} />
        <Tile label={t.stats.artists} value={formatCount(lib.artists)} now={0} />
        <Tile label={t.stats.size} value={bytes(lib.sizeBytes)} now={0} />
        <Tile label={t.stats.totalDuration} value={listenTime(lib.durationMs)} now={0} />
        <Tile label={t.stats.lossless} value={pct(lib.lossless, lib.tracks)} now={0} />
        <Tile label={t.stats.neverPlayed} value={pct(lib.neverPlayed, lib.tracks)} now={0} />
        <Tile label={t.stats.totalPlays} value={formatCount(lib.totalPlays)} now={0} />
      </div>
      <div className="stats-columns">
        <div>
          <h2 className="section-title">{t.stats.ratings}</h2>
          <Bars
            items={[5, 4, 3, 2, 1].map((s) => ({ label: "★".repeat(s), value: lib.ratings[s] ?? 0 })).concat({ label: t.stats.unrated, value: lib.ratings[0] ?? 0 })}
            total={rated + (lib.ratings[0] ?? 0)}
          />
        </div>
        <div>
          <h2 className="section-title">{t.stats.formats}</h2>
          <Bars items={lib.formats.map((f) => ({ label: f.genre, value: f.plays }))} total={lib.tracks} />
        </div>
      </div>
      <h2 className="section-title">{t.stats.added}</h2>
      <Timeline points={added.map((p) => ({ ...p, listenMs: p.plays }))} bucket="month" tip={(p) => t.count.tracks(p.plays)} />
    </>
  );
}
