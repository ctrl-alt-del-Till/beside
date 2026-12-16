import { History, ImageOff, RefreshCw, ShieldCheck, ShieldOff, Stethoscope } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { t } from "../i18n";
import { useApp } from "../lib/app";
import { doctorExamine, doctorIgnore, doctorUnignoreAll, tagHistory, type DoctorReport, type Finding, type FindingKind } from "../lib/doctor";
import { errorText } from "../lib/errors";
import { getAlbum, revealTracks } from "../lib/views";
import { DoctorFixDialog } from "./DoctorFixDialog";
import { HistoryDialog } from "./HistoryDialog";

const KINDS: FindingKind[] = ["mojibake", "splitAlbum", "compilation", "years", "trackNumbers", "noCover"];
const PAGE = 60;

/**
 * Library Doctor: tag problems with proposed fixes. Looking is always safe; writing happens
 * only in the fix dialog, after choosing each change, with a backup and undo.
 */
export function DoctorView({ revision, onChanged }: { revision: number; onChanged: () => void }) {
  const app = useApp();
  const [report, setReport] = useState<DoctorReport | null>(null);
  const [kind, setKind] = useState<FindingKind | null>(null);
  const [shown, setShown] = useState(PAGE);
  const [fixing, setFixing] = useState<Finding | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [backupsOff, setBackupsOff] = useState(false);
  useEffect(() => {
    tagHistory().then((h) => setBackupsOff(h.maxGb === 0), console.error);
  }, [historyOpen]);

  const load = () => {
    setBusy(true);
    doctorExamine().then(
      (r) => {
        setReport(r);
        setBusy(false);
      },
      (e) => {
        app.toast(errorText(e));
        setBusy(false);
      },
    );
  };
  useEffect(load, [revision]);

  const counts = useMemo(() => {
    const m = new Map<FindingKind, number>();
    for (const f of report?.findings ?? []) m.set(f.kind, (m.get(f.kind) ?? 0) + 1);
    return m;
  }, [report]);
  const list = (report?.findings ?? []).filter((f) => !kind || f.kind === kind);

  const ignore = (f: Finding) =>
    doctorIgnore(f.id).then(() => {
      setReport((r) => r && { findings: r.findings.filter((x) => x.id !== f.id), ignored: r.ignored + 1 });
      onChanged();
    }, (e) => app.toast(errorText(e)));

  const findCover = async (f: Finding) => {
    if (f.albumId === null) return;
    const album = await getAlbum(f.albumId);
    if (album) app.findCover(album.tracks);
  };

  return (
    <section className="view doctor-view">
      <div className="view-head">
        <h1 className="view-title">{t.doctor.title}</h1>
        {report && <span className="view-count">{t.doctor.count(report.findings.length)}</span>}
        <div className="view-head-actions">
          <button className="btn" onClick={() => setHistoryOpen(true)}>
            <History size={15} /> {t.history.open}
          </button>
          <button className="btn" onClick={load} disabled={busy}>
            <RefreshCw size={15} /> {t.doctor.recheck}
          </button>
        </div>
      </div>
      <p className={`doctor-safety${backupsOff ? " off" : ""}`}>
        {backupsOff ? <ShieldOff size={16} /> : <ShieldCheck size={16} />} {backupsOff ? t.doctor.safetyOff : t.doctor.safety}
      </p>

      {report && report.findings.length > 0 && (
        <div className="radio-tags doctor-kinds">
          <button className={`radio-tag${kind === null ? " active" : ""}`} onClick={() => { setKind(null); setShown(PAGE); }}>
            {t.doctor.all} · {report.findings.length}
          </button>
          {KINDS.filter((k) => counts.get(k)).map((k) => (
            <button key={k} className={`radio-tag${kind === k ? " active" : ""}`} onClick={() => { setKind(k); setShown(PAGE); }}>
              {t.doctor.kinds[k]} · {counts.get(k)}
            </button>
          ))}
        </div>
      )}

      {!report ? (
        <p className="muted">{t.doctor.examining}</p>
      ) : report.findings.length === 0 ? (
        <div className="doctor-healthy">
          <Stethoscope size={28} />
          <p>{t.doctor.healthy}</p>
        </div>
      ) : (
        <ul className="doctor-list">
          {list.slice(0, shown).map((f) => (
            <li key={f.id} className="doctor-item">
              <div className="doctor-item-main">
                <span className={`doctor-kind ${f.kind}`}>{t.doctor.kinds[f.kind]}</span>
                <span className="doctor-item-title">{f.title || t.doctor.noAlbum}</span>
                {f.subtitle && <span className="doctor-item-sub" title={f.subtitle}>{f.subtitle}</span>}
                <button
                  className="doctor-path"
                  title={t.doctor.reveal}
                  onClick={() => revealTracks(f.trackIds.slice(0, 1)).catch((e) => app.toast(errorText(e)))}
                >
                  {f.path}
                </button>
                <span className="doctor-item-text">{t.doctor.explain(f.kind, f.details, f.trackIds.length, f.tracks.length > 0)}</span>
              </div>
              <div className="doctor-item-actions">
                <button className="btn" onClick={() => ignore(f)} title={t.doctor.ignoreHint}>
                  {t.doctor.ignore}
                </button>
                {f.kind === "noCover" ? (
                  <button className="btn primary" onClick={() => findCover(f)}>
                    <ImageOff size={14} /> {t.menu.findCover}
                  </button>
                ) : (
                  <button className="btn primary" disabled={f.tracks.length === 0} onClick={() => setFixing(f)}>
                    {t.doctor.review}
                  </button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
      {list.length > shown && (
        <button className="btn doctor-more" onClick={() => setShown((s) => s + PAGE)}>
          {t.doctor.more(list.length - shown)}
        </button>
      )}
      {report && report.ignored > 0 && (
        <p className="muted small">
          {t.doctor.ignoredCount(report.ignored)}{" "}
          <button className="link-btn" onClick={() => doctorUnignoreAll().then(load, (e) => app.toast(errorText(e)))}>
            {t.doctor.showIgnored}
          </button>
        </p>
      )}

      {fixing && (
        <DoctorFixDialog
          finding={fixing}
          onCancel={() => setFixing(null)}
          onDone={(r) => {
            setFixing(null);
            if (r.written) app.toast(t.doctor.written(r.written));
            if (r.failed.length) app.toast(t.doctor.failed(r.failed.length));
            onChanged();
            // The rescan updates the library; look again after it.
            window.setTimeout(load, 1500);
          }}
        />
      )}
      {historyOpen && <HistoryDialog onClose={() => setHistoryOpen(false)} />}
    </section>
  );
}
