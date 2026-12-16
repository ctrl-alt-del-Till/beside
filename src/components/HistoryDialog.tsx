import { ChevronDown, ChevronRight, History, Undo2 } from "lucide-react";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { locale, t } from "../i18n";
import { useApp } from "../lib/app";
import { tagBackupsClear, tagHistory, tagHistoryFiles, tagUndo, type BatchInfo, type HistoryOverview } from "../lib/doctor";
import { errorText } from "../lib/errors";
import { ConfirmDialog } from "./Dialogs";
import { modalRoot } from "../lib/modal";

const date = new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" });
const gb = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });

function size(bytes: number) {
  return bytes >= 1e9 ? `${gb.format(bytes / 1e9)} GB` : `${gb.format(bytes / 1e6)} MB`;
}

/** Every batch of tag writes, with its files, and undo from the backups. */
export function HistoryDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const [data, setData] = useState<HistoryOverview | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const [files, setFiles] = useState<{ path: string; summary: string }[]>([]);
  const [confirm, setConfirm] = useState<{ batch: BatchInfo; conflicts?: string[] } | null>(null);
  const [clearing, setClearing] = useState(false);
  const [busy, setBusy] = useState(false);

  const load = () => tagHistory().then(setData, (e) => app.toast(errorText(e)));
  useEffect(() => {
    load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !confirm && !clearing && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [confirm, clearing, onClose]);

  const expand = (b: BatchInfo) => {
    if (open === b.id) return setOpen(null);
    setOpen(b.id);
    setFiles([]);
    tagHistoryFiles(b.id).then(setFiles, (e) => app.toast(errorText(e)));
  };

  const undo = async (b: BatchInfo, force: boolean) => {
    setConfirm(null);
    setBusy(true);
    try {
      const r = await tagUndo(b.id, force);
      if (r.conflicts.length) setConfirm({ batch: b, conflicts: r.conflicts });
      else app.toast(t.history.undone(r.restored));
      if (r.failed.length) app.toast(t.history.undoFailed(r.failed.length));
      app.dataChanged();
      await load();
    } catch (e) {
      app.toast(errorText(e));
    }
    setBusy(false);
  };

  const fieldsText = (summary: string) =>
    summary
      .split(",")
      .filter(Boolean)
      .map((k) => t.history.fields[k as keyof typeof t.history.fields] ?? k)
      .join(", ");

  return createPortal(
    <div className="modal-backdrop" onMouseDown={() => !busy && onClose()}>
      <div className="lyrics-dialog history-dialog" role="dialog" aria-label={t.history.title} onMouseDown={(e) => e.stopPropagation()}>
        <div className="smart-head">
          <History size={18} className="accent" />
          <h2>{t.history.title}</h2>
        </div>
        <p className="muted tag-hint">
          {data ? (data.maxGb === 0 ? t.history.hintOff : t.history.hint(data.keepDays, data.maxGb, size(data.backupBytes))) : t.libviews.loading}
        </p>
        {data && data.batches.length === 0 && <p className="muted">{t.history.empty}</p>}
        {data && data.batches.length > 0 && (
          <ul className="history-list">
            {data.batches.map((b) => (
              <li key={b.id} className={`history-batch${b.undoneAt ? " undone" : ""}`}>
                <div className="history-row">
                  <button className="icon-btn small" onClick={() => expand(b)} aria-expanded={open === b.id} aria-label={t.history.files}>
                    {open === b.id ? <ChevronDown size={15} /> : <ChevronRight size={15} />}
                  </button>
                  <div className="history-main">
                    <span className="history-label" title={b.label}>
                      <span className="history-source">{t.history.sources[b.source as keyof typeof t.history.sources] ?? b.source}</span> {b.label}
                    </span>
                    <span className="history-sub">
                      {date.format(new Date(b.createdAt * 1000))} · {t.history.fileCount(b.files)}
                      {b.undoneAt && ` · ${t.history.wasUndone}`}
                      {b.pruned && !b.undoneAt && ` · ${t.history.noBackup}`}
                    </span>
                  </div>
                  {!b.undoneAt && !b.pruned && (
                    <button className="btn" disabled={busy} onClick={() => setConfirm({ batch: b })}>
                      <Undo2 size={14} /> {t.history.undo}
                    </button>
                  )}
                </div>
                {open === b.id && (
                  <ul className="history-files">
                    {files.map((f) => (
                      <li key={f.path}>
                        <span title={f.path}>{f.path.split(/[\\/]/).pop()}</span>
                        <span className="muted">{fieldsText(f.summary)}</span>
                      </li>
                    ))}
                  </ul>
                )}
              </li>
            ))}
          </ul>
        )}
        <div className="smart-foot">
          <span className="smart-count" />
          {data && data.backupBytes > 0 && (
            <button className="btn" onClick={() => setClearing(true)}>
              {t.history.clear}
            </button>
          )}
          <button className="btn primary" onClick={onClose}>
            {t.common.close}
          </button>
        </div>
      </div>
      {confirm && !confirm.conflicts && (
        <ConfirmDialog
          title={t.history.undoTitle}
          onCancel={() => setConfirm(null)}
          buttons={[
            { label: t.common.cancel, onClick: () => setConfirm(null) },
            { label: t.history.undo, primary: true, onClick: () => undo(confirm.batch, false) },
          ]}
        >
          {t.history.undoText(confirm.batch.files)}
        </ConfirmDialog>
      )}
      {confirm?.conflicts && (
        <ConfirmDialog
          title={t.history.conflictTitle}
          onCancel={() => setConfirm(null)}
          buttons={[
            { label: t.history.keepThem, onClick: () => setConfirm(null) },
            { label: t.history.restoreAnyway, danger: true, onClick: () => undo(confirm.batch, true) },
          ]}
        >
          <p>{t.history.conflictText}</p>
          <ul className="report-list">
            {confirm.conflicts.map((c) => (
              <li key={c}>{c}</li>
            ))}
          </ul>
        </ConfirmDialog>
      )}
      {clearing && (
        <ConfirmDialog
          title={t.history.clear}
          onCancel={() => setClearing(false)}
          buttons={[
            { label: t.common.cancel, onClick: () => setClearing(false) },
            {
              label: t.history.clearConfirm,
              danger: true,
              onClick: () => {
                setClearing(false);
                tagBackupsClear().then(load, (e) => app.toast(errorText(e)));
              },
            },
          ]}
        >
          {t.history.clearText}
        </ConfirmDialog>
      )}
    </div>,
    modalRoot(),
  );
}
