import { open } from "@tauri-apps/plugin-dialog";
import { FolderPlus, RefreshCw, Trash2, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { formatCount } from "../lib/library";
import type { LibraryState } from "../lib/useLibrary";
import { setReplayGain, type PlayerState, type ReplayGainMode } from "../lib/player";
import { LastFmSettings } from "./LastFmSettings";
import { ListenBrainzSettings } from "./ListenBrainzSettings";
import { scanLabel } from "./ScanIndicator";
import { appSettingGet, appSettingSet } from "../lib/views";
import { applyTheme, loadTheme, THEMES } from "../lib/theme";

interface Props {
  library: LibraryState;
  player: PlayerState | null;
  onClose: () => void;
}

export function SettingsDialog({ library, player, onClose }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const { status, progress, lastScan, error } = library;

  useEffect(() => {
    ref.current?.showModal();
  }, []);

  const pickFolder = async () => {
    const path = await open({ directory: true, multiple: false, title: "Musikordner wählen" });
    if (typeof path === "string") await library.addFolder(path);
  };

  return (
    <dialog ref={ref} className="dialog" onClose={onClose} onClick={(e) => e.target === ref.current && onClose()}>
      <div className="dialog-header">
        <h2>Einstellungen</h2>
        <button className="icon-btn" onClick={onClose} aria-label="Schließen">
          <X size={18} />
        </button>
      </div>

      <section className="settings-section">
        <h3>Musikordner</h3>
        {status && status.folders.length > 0 ? (
          <ul className="folder-list">
            {status.folders.map((f) => (
              <li key={f}>
                <span title={f}>{f}</span>
                <button
                  className="icon-btn small"
                  onClick={() => library.removeFolder(f)}
                  aria-label={`${f} entfernen`}
                  title="Entfernen"
                >
                  <Trash2 size={14} />
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="muted">Noch kein Ordner ausgewählt.</p>
        )}
        <div className="button-row">
          <button className="btn primary" onClick={pickFolder}>
            <FolderPlus size={16} /> Ordner hinzufügen
          </button>
          <button className="btn" onClick={library.rescan} disabled={!status?.folders.length}>
            <RefreshCw size={16} /> Neu einlesen
          </button>
          <button
            className="btn"
            onClick={library.rescanFull}
            disabled={!status?.folders.length}
            title="Liest auch unveränderte Dateien neu, z. B. um Bewertungen aus MusicBee zu übernehmen. Bewertungen aus der App bleiben erhalten."
          >
            Alle Dateien neu lesen
          </button>
        </div>
        {error && <p className="error">{error}</p>}
      </section>

      <section className="settings-section">
        <h3>Wiedergabe</h3>
        <label className="setting-row">
          <span>
            ReplayGain
            <small>Gleicht die Lautstärke über die Werte aus den Tags an.</small>
          </span>
          <select
            value={player?.replayGain ?? "track"}
            onChange={(e) => setReplayGain(e.target.value as ReplayGainMode)}
          >
            <option value="off">Aus</option>
            <option value="track">Track</option>
            <option value="album">Album</option>
          </select>
        </label>
      </section>

      <section className="settings-section">
        <h3>Darstellung</h3>
        <ThemeSetting />
      </section>

      <section className="settings-section">
        <h3>Dateien</h3>
        <SwitchSetting settingKey="tags.write_back" label="Sterne und Kommentare aus der Trackliste auch in die Dateien schreiben">
          Sonst liegen sie nur in der Bibliothek. Bewertungen im MusicBee-Format, das auch foobar2000 und die meisten Tagger lesen. Der Tag-Editor schreibt immer in die Dateien.
          <br />
          Gilt ab dem Einschalten: Was vorher nur in der Bibliothek geändert wurde, landet in der Datei, sobald du es noch einmal änderst.
        </SwitchSetting>
        <SwitchSetting settingKey="lyrics.write_lrc" label="Synchronisierte Songtexte zusätzlich als .lrc-Datei speichern">
          Liegt dann neben dem Song (gleicher Name, Endung .lrc). Der normale Text kommt immer in den Tag der Datei.
        </SwitchSetting>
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
        <h3>Bibliothek</h3>
        {status && (
          <p className="muted">
            {formatCount(status.trackCount)} Titel · {formatCount(status.albumCount)} Alben
            {status.scanning && ` · ${scanLabel(progress)}`}
          </p>
        )}
        {lastScan && !status?.scanning && (
          <p className="muted">
            Letzter Scan: {formatCount(lastScan.added)} neu, {formatCount(lastScan.updated)} geändert,{" "}
            {formatCount(lastScan.removed)} entfernt, {formatCount(lastScan.unchanged)} unverändert in{" "}
            {(lastScan.elapsedMs / 1000).toLocaleString("de-DE", { maximumFractionDigits: 1 })} s
            {lastScan.failed > 0 && `, ${formatCount(lastScan.failed)} nicht lesbar`}.
          </p>
        )}
        {lastScan && lastScan.failedPaths.length > 0 && (
          <details className="failed-files">
            <summary>Nicht lesbare Dateien</summary>
            <ul>
              {lastScan.failedPaths.map((p) => (
                <li key={p}>{p}</li>
              ))}
            </ul>
          </details>
        )}
      </section>
    </dialog>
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

function ThemeSetting() {
  const [theme, setTheme] = useState(loadTheme);
  return (
    <div className="setting-row">
      <span>Akzentfarbe</span>
      <div className="theme-options" role="radiogroup" aria-label="Akzentfarbe">
        {THEMES.map((t) => (
          <button
            key={t.id}
            role="radio"
            aria-checked={theme === t.id}
            className={`theme-option${theme === t.id ? " active" : ""}`}
            onClick={() => {
              applyTheme(t.id);
              setTheme(t.id);
            }}
          >
            <span className="theme-swatch" style={{ background: t.color }} />
            {t.label}
          </button>
        ))}
      </div>
    </div>
  );
}
