import { locale, t } from "../i18n";
import { FolderOpen, Music } from "lucide-react";
import { useEffect, useState } from "react";
import { useApp } from "../lib/app";
import { coverUrl } from "../lib/library";
import { findDuplicates, ignoreDuplicates, resolveDuplicates, type DuplicateReport, type DupGroup } from "../lib/duplicates";
import { isLossless, qualityText, revealTracks } from "../lib/views";
import { errorText } from "../lib/errors";
import { ConfirmDialog } from "./Dialogs";

/** What will happen after a confirmation: per group the kept id and the ids going to the bin. */
type Plan = { keep: number; remove: number[] }[];

const PAGE = 100;
const mb = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });

/**
 * Duplicate tracks with a suggested version to keep. Files are only moved to the recycle bin
 * after the user confirmed a dialog that lists them.
 */
export function DuplicatesView({ revision, onChanged }: { revision: number; onChanged: () => void }) {
  const app = useApp();
  const [report, setReport] = useState<DuplicateReport | null>(null);
  /** The user's choice per group (signature → id to keep); the suggestion otherwise. */
  const [choice, setChoice] = useState<Record<string, number>>({});
  const [shown, setShown] = useState(PAGE);
  const [confirm, setConfirm] = useState<Plan | null>(null);
  const [failed, setFailed] = useState<string[] | null>(null);
  const [busy, setBusy] = useState(false);

  const load = () => findDuplicates().then(setReport, (e) => app.toast(errorText(e)));
  useEffect(() => {
    load();
  }, [revision]);

  if (!report) return <section className="view" />;

  const keepOf = (g: DupGroup) => choice[g.signature] ?? g.keep;
  const planFor = (groups: DupGroup[]): Plan =>
    groups.map((g) => ({ keep: keepOf(g), remove: g.tracks.map((d) => d.track.id).filter((id) => id !== keepOf(g)) }));
  const pathOf = new Map(report.groups.flatMap((g) => g.tracks.map((d) => [d.track.id, d.track.path] as const)));
  const changed = () => {
    load();
    onChanged();
  };

  const run = async (plan: Plan) => {
    setConfirm(null);
    setBusy(true);
    let trashed = 0;
    const errors: string[] = [];
    try {
      for (const step of plan) {
        const r = await resolveDuplicates(step.keep, step.remove);
        trashed += r.trashed;
        errors.push(...r.failed);
      }
    } catch (e) {
      errors.push(errorText(e));
    } finally {
      setBusy(false);
      if (trashed) app.toast(t.duplicates.done(trashed));
      if (errors.length) setFailed(errors);
      changed();
    }
  };

  const groups = report.groups;
  const inAlbums = new Set(report.albums.flatMap((a) => a.groups));
  const loose = groups.filter((_, i) => !inAlbums.has(i));

  return (
    <section className="view dup-view">
      <div className="view-head">
        <h1 className="view-title">{t.views.duplicates.label}</h1>
        <span className="view-count">{t.duplicates.groups(groups.length)}</span>
        {groups.length > 0 && (
          <div className="view-head-actions">
            <button className="btn" disabled={busy} onClick={() => setConfirm(planFor(groups))}>
              {t.duplicates.resolveAll}
            </button>
          </div>
        )}
      </div>
      <p className="muted dup-hint">{t.duplicates.hint}</p>
      <p className="muted dup-hint">{t.duplicates.safety}</p>
      {groups.length === 0 && <p className="muted">{t.duplicates.none}</p>}

      {report.albums.length > 0 && (
        <>
          <h2 className="section-title">{t.duplicates.albums}</h2>
          <div className="dup-albums">
            {report.albums.map((a) => (
              <div key={a.albums.join("|")} className="dup-album">
                <div>
                  {a.albums.map((name) => (
                    <div key={name} className="dup-album-name">
                      {name}
                    </div>
                  ))}
                  <div className="muted">{t.duplicates.albumGroups(a.groups.length)}</div>
                </div>
                <button className="btn" disabled={busy} onClick={() => setConfirm(planFor(a.groups.map((i) => groups[i])))}>
                  {t.duplicates.resolveAlbum}
                </button>
              </div>
            ))}
          </div>
        </>
      )}

      {groups.length > 0 && <h2 className="section-title">{t.duplicates.tracks}</h2>}
      {[...loose, ...groups.filter((_, i) => inAlbums.has(i))].slice(0, shown).map((g) => (
        <div key={g.signature} className="dup-group">
          {g.tracks.map((d) => {
            const tr = d.track;
            const kept = keepOf(g) === tr.id;
            return (
              <label key={tr.id} className={`dup-row${kept ? " kept" : ""}`}>
                <input type="radio" name={g.signature} checked={kept} onChange={() => setChoice((c) => ({ ...c, [g.signature]: tr.id }))} aria-label={t.duplicates.keep} />
                <span className="stat-thumb">{d.cover ? <img src={coverUrl(d.cover, "s")} alt="" draggable={false} /> : <Music size={14} />}</span>
                <span className="dup-main">
                  <span className="dup-title">
                    {tr.title} <span className="muted">· {tr.artist}</span>
                    {tr.id === g.keep && <span className="dup-suggested">{t.duplicates.suggested}</span>}
                  </span>
                  <span className="muted">
                    {tr.album}
                    {tr.year ? ` · ${tr.year}` : ""} · {"★".repeat(tr.rating)}
                    {tr.rating ? " · " : ""}
                    {t.duplicates.plays(tr.playCount)}
                    {d.playlists > 0 && ` · ${t.duplicates.playlists(d.playlists)}`}
                  </span>
                  <span className="dup-path" title={tr.path}>
                    {tr.path}
                  </span>
                </span>
                <span className={`format-badge${isLossless(tr.format) ? " lossless" : ""}`}>
                  {tr.format} · {qualityText(tr)}
                </span>
                <span className="muted dup-size">{mb.format(d.fileSize / 1024 ** 2)} MB</span>
                <button
                  className="icon-btn"
                  title={t.duplicates.reveal}
                  aria-label={t.duplicates.reveal}
                  onClick={(e) => {
                    e.preventDefault();
                    revealTracks([tr.id]).catch((err) => app.toast(errorText(err)));
                  }}
                >
                  <FolderOpen size={16} />
                </button>
              </label>
            );
          })}
          <div className="dup-actions">
            <button
              className="btn"
              disabled={busy}
              onClick={() => ignoreDuplicates(g.tracks.map((d) => d.track.id)).then(changed, (e) => app.toast(errorText(e)))}
            >
              {t.duplicates.notDuplicate}
            </button>
            <button className="btn primary" disabled={busy} onClick={() => setConfirm(planFor([g]))}>
              {t.duplicates.resolve}
            </button>
          </div>
        </div>
      ))}
      {groups.length > shown && (
        <button className="btn dup-more" onClick={() => setShown((n) => n + PAGE)}>
          {t.duplicates.more(Math.min(PAGE, groups.length - shown))}
        </button>
      )}

      {confirm && (
        <ConfirmDialog
          title={t.duplicates.confirmTitle(confirm.reduce((n, s) => n + s.remove.length, 0))}
          onCancel={() => setConfirm(null)}
          // Cancel last: it gets the focus, so Enter does not delete anything.
          buttons={[
            { label: t.duplicates.confirm, danger: true, onClick: () => run(confirm) },
            { label: t.common.cancel, onClick: () => setConfirm(null) },
          ]}
        >
          <p>{t.duplicates.confirmText}</p>
          <ul className="report-list">
            {confirm.flatMap((s) => s.remove).map((id) => (
              <li key={id}>{pathOf.get(id)}</li>
            ))}
          </ul>
        </ConfirmDialog>
      )}
      {failed && (
        <ConfirmDialog title={t.duplicates.failedTitle} onCancel={() => setFailed(null)} buttons={[{ label: t.common.ok, primary: true, onClick: () => setFailed(null) }]}>
          <p>{t.duplicates.failedText}</p>
          <ul className="report-list">
            {failed.map((f) => (
              <li key={f}>{f}</li>
            ))}
          </ul>
        </ConfirmDialog>
      )}
    </section>
  );
}
