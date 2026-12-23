import { lang, LANGS, locale, setLang, t, type Lang } from "../i18n";
import { open, save } from "@tauri-apps/plugin-dialog";
import { relaunch } from "@tauri-apps/plugin-process";
import { dbBackupNow, dbBackupRestore, dbBackupSave, dbBackups, dbBackupsReveal, type DbBackup } from "../lib/dbBackup";
import { FolderPlus, RefreshCw, Search, Trash2, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useSettingsFilter } from "../lib/settingsSearch";
import { useAutomix } from "./QueuePanel";
import { formatCount } from "../lib/library";
import type { LibraryState } from "../lib/useLibrary";
import {
  exclusiveSupported,
  getCrossfade,
  getOutputMode,
  setCrossfade,
  outputDevices,
  setOutputDevice,
  setOutputMode,
  setReplayGain,
  setReplayGainPreferMeasured,
  type OutputDevices,
  type OutputMode,
  type PlayerState,
  type ReplayGainMode,
} from "../lib/player";
import { LastFmSettings } from "./LastFmSettings";
import { ListenBrainzSettings } from "./ListenBrainzSettings";
import { DiscogsSettings } from "./DiscogsSettings";
import { NavidromeSettings } from "./NavidromeSettings";
import { AboutDialog } from "./AboutDialog";
import { HistoryDialog } from "./HistoryDialog";
import { ConfirmDialog } from "./Dialogs";
import { BACKUP_LIMITS, tagBackupLimitSet, tagBackupsClear, tagHistory, type HistoryOverview } from "../lib/doctor";
import { analysisLabel, scanLabel } from "./ScanIndicator";
import { SETTING_ANALYSIS_WRITE_TAGS } from "../lib/analysis";
import { errorText } from "../lib/errors";
import { appSettingGet, appSettingSet } from "../lib/views";
import { saveAppearance, THEMES, tooDark, useAppearance, type Appearance } from "../lib/theme";
import { KEY_FORMATS, loadKeyFormat, saveKeyFormat, type KeyFormat } from "../lib/keys";
import { keepOpenWhileOverlay } from "../lib/modal";

interface Props {
  library: LibraryState;
  player: PlayerState | null;
  onClose: () => void;
}

export function SettingsDialog({ library, player, onClose }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const { status, progress, lastScan, error } = library;
  const [aboutOpen, setAboutOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [query, setQuery] = useState("");
  const gridRef = useRef<HTMLDivElement>(null);
  const matches = useSettingsFilter(gridRef, query);

  useEffect(() => {
    ref.current?.showModal();
  }, []);

  const pickFolder = async () => {
    const path = await open({ directory: true, multiple: false, title: t.settings.pickFolder });
    if (typeof path === "string") await library.addFolder(path);
  };

  return (
    <dialog ref={ref} className="dialog settings-dialog" onClose={onClose} onCancel={keepOpenWhileOverlay} onClick={(e) => e.target === ref.current && onClose()}>
      <div className="dialog-header settings-header">
        <h2>{t.settings.title}</h2>
        <label className="settings-search">
          <Search size={15} />
          <input
            type="search"
            autoFocus
            value={query}
            placeholder={t.settings.searchPlaceholder}
            aria-label={t.settings.searchPlaceholder}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && query) {
                e.preventDefault();
                setQuery("");
              }
            }}
          />
        </label>
        <button className="icon-btn" onClick={onClose} aria-label={t.common.close}>
          <X size={18} />
        </button>
      </div>
      {query.trim() && matches === 0 && <p className="muted settings-nothing">{t.settings.searchNothing(query.trim())}</p>}
      <div className="settings-grid" ref={gridRef}>

      <section className="settings-section">
        <h3>{t.settings.folders}</h3>
        {status && status.folders.length > 0 ? (
          <ul className="folder-list">
            {status.folders.map((f) => (
              <li key={f}>
                <span title={f}>{f}</span>
                <button
                  className="icon-btn small"
                  onClick={() => library.removeFolder(f)}
                  aria-label={t.settings.removeFolder(f)}
                  title={t.common.remove}
                >
                  <Trash2 size={14} />
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="muted">{t.settings.noFolder}</p>
        )}
        <div className="button-row">
          <button className="btn primary" onClick={pickFolder}>
            <FolderPlus size={16} /> {t.settings.addFolder}
          </button>
          <button className="btn" onClick={library.rescan} disabled={!status?.folders.length}>
            <RefreshCw size={16} /> {t.settings.rescan}
          </button>
          <button
            className="btn"
            onClick={library.rescanFull}
            disabled={!status?.folders.length}
            title={t.settings.rescanFullHint}
          >
            {t.settings.rescanFull}
          </button>
        </div>
        {error && <p className="error">{error}</p>}
      </section>

      <section className="settings-section">
        <h3>{t.settings.playback}</h3>
        <label className="setting-row">
          <span>
            ReplayGain
            <small>{t.settings.replayGainHint}</small>
          </span>
          <select
            value={player?.replayGain ?? "track"}
            onChange={(e) => setReplayGain(e.target.value as ReplayGainMode)}
          >
            <option value="off">{t.common.off}</option>
            <option value="track">{t.settings.replayGainTrack}</option>
            <option value="album">{t.settings.replayGainAlbum}</option>
          </select>
        </label>
        <label className="setting-row check">
          <span>
            {t.settings.replayGainPreferMeasured}
            <small>{t.settings.replayGainPreferMeasuredHint}</small>
          </span>
          <input
            type="checkbox"
            checked={player?.replayGainPreferMeasured ?? false}
            onChange={(e) => setReplayGainPreferMeasured(e.target.checked).catch(console.error)}
          />
        </label>
        <LoudnessSetting library={library} />
        <AutomixSetting />
        <CrossfadeSetting />
        <DeviceSetting />
        {exclusiveSupported() && <ExclusiveSetting />}
      </section>

      <section className="settings-section">
        <h3>{t.settings.appearance}</h3>
        <LanguageSetting />
        <AppearanceSettings />
        <KeyFormatSetting />
      </section>

      <section className="settings-section">
        <h3>{t.settings.files}</h3>
        <SwitchSetting settingKey="tags.write_back" label={t.settings.writeBack}>
          {t.settings.writeBackHint}
          <br />
          {t.settings.writeBackHint2}
        </SwitchSetting>
        <SwitchSetting settingKey="lyrics.write_lrc" label={t.settings.writeLrc}>
          {t.settings.writeLrcHint}
        </SwitchSetting>
        <BackupSetting onOpenHistory={() => setHistoryOpen(true)} />
        <DbBackupSetting />
        {historyOpen && <HistoryDialog onClose={() => setHistoryOpen(false)} />}
      </section>

      <section className="settings-section">
        <h3>{t.settings.analysis}</h3>
        <AnalysisSetting library={library} />
      </section>

      <section className="settings-section">
        <h3>{t.quality.title}</h3>
        <QualitySetting library={library} />
      </section>

      <section className="settings-section">
        <h3>Navidrome</h3>
        <NavidromeSettings />
      </section>

      <section className="settings-section">
        <h3>ListenBrainz</h3>
        <ListenBrainzSettings />
      </section>

      <section className="settings-section">
        <h3>Last.fm</h3>
        <LastFmSettings />
      </section>

      <section className="settings-section">
        <h3>Discogs</h3>
        <DiscogsSettings />
      </section>

      <section className="settings-section">
        <h3>{t.settings.library}</h3>
        {status && (
          <p className="muted">
            {t.settings.libraryCounts(formatCount(status.trackCount), formatCount(status.albumCount))}
            {status.scanning && ` · ${scanLabel(progress)}`}
          </p>
        )}
        {lastScan && !status?.scanning && (
          <p className="muted">
            {t.settings.lastScan(
              formatCount(lastScan.added),
              formatCount(lastScan.updated),
              formatCount(lastScan.removed),
              formatCount(lastScan.unchanged),
              (lastScan.elapsedMs / 1000).toLocaleString(locale, { maximumFractionDigits: 1 }),
            )}
            {lastScan.failed > 0 && t.settings.lastScanFailed(formatCount(lastScan.failed))}.
          </p>
        )}
        {lastScan && lastScan.failedPaths.length > 0 && (
          <details className="failed-files">
            <summary>{t.settings.unreadableFiles}</summary>
            <ul>
              {lastScan.failedPaths.map((p) => (
                <li key={p}>{p}</li>
              ))}
            </ul>
          </details>
        )}
      </section>

      <section className="settings-section">
        <h3>{t.about.section}</h3>
        <button className="btn" onClick={() => setAboutOpen(true)}>
          {t.about.open}
        </button>
      </section>
      {aboutOpen && <AboutDialog onClose={() => setAboutOpen(false)} />}
      </div>
    </dialog>
  );
}

/** Detect missing keys/BPM for the whole library, with progress and the last result. */
function AnalysisSetting({ library }: { library: LibraryState }) {
  const { running, progress, last, missing } = library.analysis;
  const [error, setError] = useState<string | null>(null);
  return (
    <>
      <p className="muted">{t.settings.analysisHint}</p>
      <p className="muted">
        {running
          ? analysisLabel(progress)
          : missing !== null && (missing > 0 ? t.settings.analysisMissing(formatCount(missing)) : t.settings.analysisNone)}
      </p>
      {last && !running && (
        <p className="muted">
          {t.settings.analysisLast(formatCount(last.done), formatCount(last.bpmFound), formatCount(last.keyFound), formatCount(last.danceFound), formatCount(last.failed), last.cancelled)}
        </p>
      )}
      <div className="button-row settings-action">
        {running ? (
          <button className="btn" onClick={library.cancelAnalysis}>
            {t.settings.analysisCancel}
          </button>
        ) : (
          <button
            className="btn"
            disabled={!missing}
            onClick={() => {
              setError(null);
              library.analyze().catch((e) => setError(errorText(e)));
            }}
          >
            {t.settings.analyse}
          </button>
        )}
        {!running && <span className="muted settings-action-note">{t.settings.takesLong}</span>}
      </div>
      {error && <p className="error">{error}</p>}
      <SwitchSetting settingKey={SETTING_ANALYSIS_WRITE_TAGS} label={t.settings.analysisWriteTags}>
        {t.settings.analysisWriteTagsHint}
      </SwitchSetting>
    </>
  );
}

/** Loudness measurement for ReplayGain over the whole library, with progress and the last result. */
function LoudnessSetting({ library }: { library: LibraryState }) {
  const { running, progress, last, missing } = library.loudness;
  const [error, setError] = useState<string | null>(null);
  return (
    <div className="setting-sub">
      <p className="muted">{t.loudness.settingsHint}</p>
      <p className="muted">
        {running
          ? t.scan.measuringLoudness(formatCount(progress?.done ?? 0), progress ? formatCount(progress.total) : "…")
          : missing !== null && (missing > 0 ? t.loudness.missing(formatCount(missing)) : t.loudness.none)}
      </p>
      {last && !running && <p className="muted">{t.loudness.last(formatCount(last.done), formatCount(last.failed), last.cancelled)}</p>}
      <div className="button-row settings-action">
        {running ? (
          <button className="btn" onClick={library.cancelLoudness}>
            {t.loudness.cancel}
          </button>
        ) : (
          <button
            className="btn"
            disabled={!missing}
            onClick={() => {
              setError(null);
              library.measureLoudness().catch((e) => setError(errorText(e)));
            }}
          >
            {t.loudness.start}
          </button>
        )}
        {!running && <span className="muted settings-action-note">{t.settings.takesLong}</span>}
      </div>
      {error && <p className="error">{error}</p>}
    </div>
  );
}

/** Sound quality check for the whole library, with progress and the last result. */
function QualitySetting({ library }: { library: LibraryState }) {
  const { running, progress, last, missing } = library.quality;
  const [error, setError] = useState<string | null>(null);
  return (
    <>
      <p className="muted">{t.quality.settingsHint}</p>
      <p className="muted">
        {running
          ? t.scan.checkingQuality(formatCount(progress?.done ?? 0), progress ? formatCount(progress.total) : "…")
          : missing !== null && (missing > 0 ? t.quality.missing(formatCount(missing)) : t.quality.none)}
      </p>
      {last && !running && (
        <p className="muted">{t.quality.last(formatCount(last.done), formatCount(last.suspicious), formatCount(last.failed), last.cancelled)}</p>
      )}
      <div className="button-row settings-action">
        {running ? (
          <button className="btn" onClick={library.cancelQuality}>
            {t.quality.cancel}
          </button>
        ) : (
          <button
            className="btn"
            disabled={!missing}
            onClick={() => {
              setError(null);
              library.checkQuality().catch((e) => setError(errorText(e)));
            }}
          >
            {t.quality.start}
          </button>
        )}
        {!running && <span className="muted settings-action-note">{t.settings.takesLong}</span>}
      </div>
      {error && <p className="error">{error}</p>}
    </>
  );
}

/** Checkbox for an on/off setting stored in the library ("1" / "0"). */
function SwitchSetting({ settingKey, label, children }: { settingKey: string; label: string; children: ReactNode }) {
  const [on, setOn] = useState(false);
  useEffect(() => {
    appSettingGet(settingKey).then((v) => setOn(v === "1"), console.error);
  }, [settingKey]);
  return (
    <label className="setting-row check">
      <span>
        {label}
        <small>{children}</small>
      </span>
      <input
        type="checkbox"
        checked={on}
        onChange={async (e) => {
          setOn(e.target.checked);
          await appSettingSet(settingKey, e.target.checked ? "1" : "0");
        }}
      />
    </label>
  );
}

function AppearanceSettings() {
  const a = useAppearance();
  const set = (change: Partial<Appearance>) => saveAppearance({ ...a, ...change });
  return (
    <>
      <div className="setting-row">
        <span>
          {t.settings.accent}
          {a.theme === "custom" && tooDark(a.custom) && <small>{t.settings.accentTooDark}</small>}
        </span>
        <div className="theme-options" role="radiogroup" aria-label={t.settings.accent}>
          {THEMES.map((th) => (
            <button
              key={th.id}
              role="radio"
              aria-checked={a.theme === th.id}
              className={`theme-option${a.theme === th.id ? " active" : ""}`}
              onClick={() => set({ theme: th.id })}
            >
              <span className="theme-swatch" style={{ background: th.color }} />
              {t.settings.themes[th.id]}
            </button>
          ))}
          <label
            role="radio"
            aria-checked={a.theme === "custom"}
            className={`theme-option theme-custom${a.theme === "custom" ? " active" : ""}`}
            title={t.settings.customAccent}
            onClick={() => a.theme !== "custom" && set({ theme: "custom" })}
          >
            <span className="theme-swatch" style={{ background: a.custom }} />
            {t.settings.themes.custom}
            <input
              type="color"
              value={a.custom}
              aria-label={t.settings.customAccent}
              onChange={(e) => set({ theme: "custom", custom: e.target.value })}
            />
          </label>
        </div>
      </div>
      <label className="setting-row">
        <span>
          {t.settings.background}
          <small>{t.settings.backgroundHint}</small>
        </span>
        <select value={a.background} onChange={(e) => set({ background: e.target.value as Appearance["background"] })}>
          <option value="dark">{t.settings.backgrounds.dark}</option>
          <option value="oled">{t.settings.backgrounds.oled}</option>
        </select>
      </label>
      <label className="setting-row">
        <span>
          {t.settings.density}
          <small>{t.settings.densityHint}</small>
        </span>
        <select value={a.density} onChange={(e) => set({ density: e.target.value as Appearance["density"] })}>
          <option value="comfortable">{t.settings.densities.comfortable}</option>
          <option value="compact">{t.settings.densities.compact}</option>
        </select>
      </label>
      <label className="setting-row check">
        <span>
          {t.settings.coverHeader}
          <small>{t.settings.coverHeaderHint}</small>
        </span>
        <input type="checkbox" checked={a.coverHeader} onChange={(e) => set({ coverHeader: e.target.checked })} />
      </label>
      <label className="setting-row check">
        <span>
          {t.settings.coverAccent}
          <small>{t.settings.coverAccentHint}</small>
        </span>
        <input type="checkbox" checked={a.coverAccent} onChange={(e) => set({ coverAccent: e.target.checked })} />
      </label>
    </>
  );
}

function LanguageSetting() {
  return (
    <label className="setting-row">
      <span>
        {t.settings.language}
        <small>{t.settings.languageHint}</small>
      </span>
      <select value={lang} onChange={(e) => setLang(e.target.value as Lang)}>
        {LANGS.map((l) => (
          <option key={l.id} value={l.id}>
            {l.label}
          </option>
        ))}
      </select>
    </label>
  );
}

function KeyFormatSetting() {
  const [value, setValue] = useState(loadKeyFormat);
  return (
    <label className="setting-row">
      <span>
        {t.settings.keyFormat}
        <small>{t.settings.languageHint}</small>
      </span>
      <select
        value={value}
        onChange={(e) => {
          const f = e.target.value as KeyFormat;
          saveKeyFormat(f);
          setValue(f);
          location.reload();
        }}
      >
        {KEY_FORMATS.map((f) => (
          <option key={f} value={f}>
            {t.settings.keyFormats[f]}
          </option>
        ))}
      </select>
    </label>
  );
}

/** Exclusive mode (WASAPI), DoP and fixed volume. */
function ExclusiveSetting() {
  const [mode, setMode] = useState<OutputMode | null>(null);
  useEffect(() => {
    getOutputMode().then(setMode, console.error);
  }, []);
  if (!mode) return null;
  const change = (next: OutputMode) => {
    setMode(next);
    setOutputMode(next).catch(console.error);
  };
  return (
    <>
      <label className="setting-row check">
        <span>
          {t.settings.exclusive}
          <small>{t.settings.exclusiveHint}</small>
        </span>
        <input type="checkbox" checked={mode.exclusive} onChange={(e) => change({ ...mode, exclusive: e.target.checked })} />
      </label>
      {mode.exclusive && (
        <div className="setting-sub">
          <label className="setting-row check">
            <span>
              {t.settings.fixedVolume}
              <small>{t.settings.fixedVolumeHint}</small>
            </span>
            <input type="checkbox" checked={mode.fixedVolume} onChange={(e) => change({ ...mode, fixedVolume: e.target.checked })} />
          </label>
          <label className="setting-row check">
            <span>
              {t.settings.dop}
              <small>{t.settings.dopHint}</small>
            </span>
            <input type="checkbox" checked={mode.dop} onChange={(e) => change({ ...mode, dop: e.target.checked })} />
          </label>
        </div>
      )}
    </>
  );
}

function AutomixSetting() {
  const [on, set] = useAutomix();
  return (
    <label className="setting-row check">
      <span>
        {t.automix.setting}
        <small>{t.automix.settingHint}</small>
      </span>
      <input type="checkbox" checked={on} onChange={(e) => set(e.target.checked)} />
    </label>
  );
}

/** Size limit for tag backups (0 = none kept), space in use, clear now, write history. */
function BackupSetting({ onOpenHistory }: { onOpenHistory: () => void }) {
  const [data, setData] = useState<HistoryOverview | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const load = () => tagHistory().then(setData, console.error);
  useEffect(() => {
    load();
  }, []);
  return (
    <>
      <label className="setting-row">
        <span>
          {t.history.limit}
          <small>{data?.maxGb === 0 ? t.history.limitOffHint : t.history.limitHint(data?.keepDays ?? 30)}</small>
        </span>
        <select
          value={data?.maxGb ?? 2}
          disabled={!data}
          onChange={(e) => {
            const gb = Number(e.target.value);
            setData((d) => d && { ...d, maxGb: gb });
            tagBackupLimitSet(gb).then(load, console.error);
          }}
        >
          {BACKUP_LIMITS.map((gb) => (
            <option key={gb} value={gb}>
              {gb === 0 ? t.history.limitOff : `${gb} GB`}
            </option>
          ))}
        </select>
      </label>
      <div className="button-row settings-action">
        <button className="btn" onClick={onOpenHistory}>
          {t.history.open}
        </button>
        <button className="btn" disabled={!data?.backupBytes} onClick={() => setConfirmClear(true)}>
          {t.history.clearNow}
        </button>
        {data && <span className="muted settings-action-note">{t.history.used(formatBytes(data.backupBytes))}</span>}
      </div>
      {confirmClear && (
        <ConfirmDialog
          title={t.history.clear}
          onCancel={() => setConfirmClear(false)}
          buttons={[
            { label: t.common.cancel, onClick: () => setConfirmClear(false) },
            {
              label: t.history.clearConfirm,
              danger: true,
              onClick: () => {
                setConfirmClear(false);
                tagBackupsClear().then(load, console.error);
              },
            },
          ]}
        >
          {t.history.clearText}
        </ConfirmDialog>
      )}
    </>
  );
}

const formatDate = (ms: number) => new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(ms);

/** Emergency copies of the library database: automatic ones, save elsewhere, restore. */
function DbBackupSetting() {
  const [list, setList] = useState<DbBackup[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [warnSave, setWarnSave] = useState(false);
  const [picking, setPicking] = useState(false);
  const [restore, setRestore] = useState<{ path: string; label: string } | null>(null);
  const load = () => dbBackups().then(setList, console.error);
  useEffect(() => {
    load();
  }, []);

  const run = async (action: () => Promise<unknown>, done?: string) => {
    setBusy(true);
    setError(null);
    setNote(null);
    try {
      await action();
      if (done) setNote(done);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
      load();
    }
  };

  const saveAs = async () => {
    setWarnSave(false);
    const day = new Date().toISOString().slice(0, 10);
    const path = await save({ title: t.dbBackup.saveAs, defaultPath: `BeSide-${day}.db`, filters: [{ name: t.dbBackup.fileFilter, extensions: ["db"] }] });
    if (path) run(() => dbBackupSave(path), t.dbBackup.saved);
  };

  const pickFile = async () => {
    setPicking(false);
    const path = await open({ multiple: false, title: t.dbBackup.pickFile, filters: [{ name: t.dbBackup.fileFilter, extensions: ["db"] }] });
    if (typeof path === "string") setRestore({ path, label: path });
  };

  const latest = list?.find((b) => b.kind !== "restore");
  const kindLabel = (b: DbBackup) => t.dbBackup.kinds[b.kind];

  return (
    <>
      <div className="setting-row">
        <span>
          {t.dbBackup.title}
          <small>{t.dbBackup.hint}</small>
          <small>{latest ? t.dbBackup.last(formatDate(latest.created)) : t.dbBackup.none}</small>
        </span>
      </div>
      <div className="button-row settings-action">
        <button className="btn" disabled={busy} onClick={() => run(dbBackupNow, t.dbBackup.done)}>
          {t.dbBackup.now}
        </button>
        <button className="btn" disabled={busy} onClick={() => setWarnSave(true)}>
          {t.dbBackup.saveAs}
        </button>
        <button className="btn" disabled={busy} onClick={() => setPicking(true)}>
          {t.dbBackup.restore}
        </button>
        <button className="btn" onClick={() => dbBackupsReveal().catch((e) => setError(errorText(e)))}>
          {t.dbBackup.reveal}
        </button>
      </div>
      {busy && <p className="muted">{t.dbBackup.working}</p>}
      {note && <p className="muted">{note}</p>}
      {error && <p className="error">{error}</p>}
      {warnSave && (
        <ConfirmDialog
          title={t.dbBackup.saveAs}
          onCancel={() => setWarnSave(false)}
          buttons={[
            { label: t.common.cancel, onClick: () => setWarnSave(false) },
            { label: t.dbBackup.saveContinue, primary: true, onClick: saveAs },
          ]}
        >
          {t.dbBackup.tokenWarning}
        </ConfirmDialog>
      )}
      {picking && (
        <ConfirmDialog
          title={t.dbBackup.restoreTitle}
          onCancel={() => setPicking(false)}
          buttons={[
            { label: t.common.cancel, onClick: () => setPicking(false) },
            { label: t.dbBackup.pickFile, onClick: pickFile },
          ]}
        >
          {list?.length ? (
            <div className="db-backup-list">
              {list.map((b) => (
                <button
                  key={b.path}
                  className="menu-item"
                  onClick={() => {
                    setPicking(false);
                    setRestore({ path: b.path, label: `${formatDate(b.created)} · ${kindLabel(b)}` });
                  }}
                >
                  <span>{formatDate(b.created)}</span>
                  <span className="muted">
                    {kindLabel(b)} · {formatBytes(b.bytes)}
                  </span>
                </button>
              ))}
            </div>
          ) : (
            <p className="muted">{t.dbBackup.noneYet}</p>
          )}
        </ConfirmDialog>
      )}
      {restore && (
        <ConfirmDialog
          title={t.dbBackup.restoreTitle}
          onCancel={() => setRestore(null)}
          buttons={[
            { label: t.common.cancel, onClick: () => setRestore(null) },
            {
              label: t.dbBackup.restoreConfirm,
              danger: true,
              onClick: () => {
                const { path } = restore;
                setRestore(null);
                run(async () => {
                  await dbBackupRestore(path);
                  await relaunch();
                });
              },
            },
          ]}
        >
          <p>
            <strong>{restore.label}</strong>
          </p>
          <p>{t.dbBackup.restoreText}</p>
        </ConfirmDialog>
      )}
    </>
  );
}

function formatBytes(bytes: number) {
  const f = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
  return bytes >= 1e9 ? `${f.format(bytes / 1e9)} GB` : `${f.format(bytes / 1e6)} MB`;
}

const CROSSFADE_STEPS = [0, 2000, 4000, 6000, 8000, 10000, 12000];

function CrossfadeSetting() {
  const [ms, setMs] = useState<number | null>(null);
  useEffect(() => {
    getCrossfade().then(setMs, console.error);
  }, []);
  return (
    <label className="setting-row">
      <span>
        {t.settings.crossfade}
        <small>{t.settings.crossfadeHint}</small>
      </span>
      <select
        value={ms ?? 0}
        disabled={ms === null}
        onChange={(e) => {
          const v = Number(e.target.value);
          setMs(v);
          setCrossfade(v).catch(console.error);
        }}
      >
        {CROSSFADE_STEPS.map((v) => (
          <option key={v} value={v}>
            {v === 0 ? t.settings.crossfadeOff : t.settings.crossfadeSeconds(v / 1000)}
          </option>
        ))}
      </select>
    </label>
  );
}

function DeviceSetting() {
  const [list, setList] = useState<OutputDevices | null>(null);
  useEffect(() => {
    outputDevices().then(setList, console.error);
  }, []);
  // A chosen device that is unplugged stays selected (BeSide uses it again when it is back).
  const missing = list?.selected && !list.devices.some((d) => d.id === list.selected);
  return (
    <label className="setting-row">
      <span>
        {t.settings.outputDevice}
        <small>{t.settings.outputDeviceHint}</small>
      </span>
      <select
        className="device-select"
        value={list?.selected ?? ""}
        disabled={!list}
        onChange={(e) => {
          const id = e.target.value || null;
          setList((l) => (l ? { ...l, selected: id } : l));
          setOutputDevice(id).catch(console.error);
        }}
      >
        <option value="">{t.settings.systemDefault(list?.defaultName ?? null)}</option>
        {missing && <option value={list.selected!}>{list.selected}</option>}
        {list?.devices.map((d) => (
          <option key={d.id} value={d.id}>
            {d.name}
          </option>
        ))}
      </select>
    </label>
  );
}
