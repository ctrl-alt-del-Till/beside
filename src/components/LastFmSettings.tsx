import { FolderOpen, LogIn, LogOut, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import {
  lastfmBeginAuth,
  lastfmFinishAuth,
  scrobbleFlush,
  openExternal,
  lastfmLogout,
  lastfmOpenConfigFolder,
  lastfmReload,
  lastfmSetOptions,
  lastfmStatus,
  type LastFmStatus,
} from "../lib/scrobble";

const POLL_MS = 3000;
const POLL_LIMIT_MS = 5 * 60_000;

export function LastFmSettings() {
  const [status, setStatus] = useState<LastFmStatus | null>(null);
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const poll = useRef<number>(undefined);

  useEffect(() => {
    lastfmStatus().then(setStatus, (e) => setError(String(e)));
    return () => clearInterval(poll.current);
  }, []);

  // Keep the queue count fresh while the dialog is open.
  useEffect(() => {
    const t = window.setInterval(() => lastfmStatus().then(setStatus, () => {}), 5000);
    return () => clearInterval(t);
  }, []);

  const signIn = async () => {
    setError(null);
    try {
      const token = await lastfmBeginAuth();
      setWaiting(true);
      const started = Date.now();
      clearInterval(poll.current);
      // The user confirms in the browser; ask Last.fm until the session exists.
      poll.current = window.setInterval(async () => {
        try {
          const user = await lastfmFinishAuth(token);
          if (user) {
            clearInterval(poll.current);
            setWaiting(false);
            setStatus(await lastfmStatus());
          } else if (Date.now() - started > POLL_LIMIT_MS) {
            clearInterval(poll.current);
            setWaiting(false);
            setError("Zeit abgelaufen. Bitte noch einmal verbinden.");
          }
        } catch (e) {
          clearInterval(poll.current);
          setWaiting(false);
          setError(String(e));
        }
      }, POLL_MS);
    } catch (e) {
      setError(String(e));
    }
  };

  if (!status) return null;

  if (!status.configured) {
    return (
      <div className="lastfm">
        <p className="muted">
          Last.fm verlangt seit Dezember 2026 für eigene API-Schlüssel ein Pro-Abo. Ohne Schlüssel bleibt Last.fm aus,
          ListenBrainz oben funktioniert trotzdem. Mit Pro legst du den Schlüssel unter{" "}
          <button className="link-btn" onClick={() => openExternal("https://www.last.fm/api/account/create")}>
            last.fm/api/account/create
          </button>{" "}
          an und speicherst ihn als Datei:
        </p>
        <code className="code-block">{status.configPath}</code>
        <pre className="code-block">{`{\n  "api_key": "…",\n  "api_secret": "…"\n}`}</pre>
        <div className="button-row">
          <button className="btn" onClick={() => lastfmOpenConfigFolder().catch((e) => setError(String(e)))}>
            <FolderOpen size={16} /> Ordner öffnen
          </button>
          <button className="btn primary" onClick={async () => setStatus(await lastfmReload())}>
            <RefreshCw size={16} /> Neu laden
          </button>
        </div>
        {error && <p className="error">{error}</p>}
      </div>
    );
  }

  if (!status.user) {
    return (
      <div className="lastfm">
        {waiting ? (
          <p className="muted">
            Im Browser hat sich Last.fm geöffnet. Bestätige dort den Zugriff, die Anmeldung schließt sich dann von selbst ab …
          </p>
        ) : (
          <p className="muted">Verbinde dein Last.fm-Konto, um gespielte Titel zu scrobbeln.</p>
        )}
        <div className="button-row">
          <button className="btn primary" onClick={signIn} disabled={waiting}>
            <LogIn size={16} /> {waiting ? "Warte auf Bestätigung …" : "Mit Last.fm verbinden"}
          </button>
        </div>
        {(error || status.lastError) && <p className="error">{error ?? status.lastError}</p>}
      </div>
    );
  }

  const setOptions = async (scrobbling: boolean, loveSync: boolean) => setStatus(await lastfmSetOptions(scrobbling, loveSync));

  return (
    <div className="lastfm">
      <div className="setting-row">
        <span>
          Verbunden als <strong>{status.user}</strong>
          <small>
            {status.pending > 0
              ? `${status.pending} Scrobble${status.pending === 1 ? "" : "s"} warten auf das Senden.`
              : "Alle Scrobbles sind übertragen."}
          </small>
        </span>
        <div className="button-row">
          {status.pending > 0 && (
            <button className="btn" onClick={() => scrobbleFlush()} title="Jetzt senden">
              <RefreshCw size={16} />
            </button>
          )}
          <button className="btn" onClick={async () => setStatus(await lastfmLogout())}>
            <LogOut size={16} /> Abmelden
          </button>
        </div>
      </div>
      <label className="setting-row check">
        <span>
          Scrobbeln
          <small>„Läuft gerade“ beim Start, Scrobble nach der Hälfte oder 4 Minuten. Offline wird gesammelt und später gesendet.</small>
        </span>
        <input type="checkbox" checked={status.scrobbling} onChange={(e) => setOptions(e.target.checked, status.loveSync)} />
      </label>
      <label className="setting-row check">
        <span>
          5 Sterne = Herz bei Last.fm
          <small>Bewerten mit 5 Sternen setzt ein Herz, weniger Sterne nehmen es wieder weg.</small>
        </span>
        <input type="checkbox" checked={status.loveSync} onChange={(e) => setOptions(status.scrobbling, e.target.checked)} />
      </label>
      {status.lastError && <p className="error">{status.lastError}</p>}
    </div>
  );
}
