import { ExternalLink, LogIn, LogOut, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import {
  listenbrainzConnect,
  listenbrainzDisconnect,
  listenbrainzSetScrobbling,
  listenbrainzStatus,
  openExternal,
  scrobbleFlush,
  type ListenBrainzStatus,
} from "../lib/scrobble";

const TOKEN_PAGE = "https://listenbrainz.org/settings/";

export function ListenBrainzSettings() {
  const [status, setStatus] = useState<ListenBrainzStatus | null>(null);
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    listenbrainzStatus().then(setStatus, (e) => setError(String(e)));
    const t = window.setInterval(() => listenbrainzStatus().then(setStatus, () => {}), 5000);
    return () => clearInterval(t);
  }, []);

  if (!status) return null;

  if (!status.user) {
    return (
      <form
        className="lastfm"
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          setError(null);
          try {
            setStatus(await listenbrainzConnect(token));
            setToken("");
          } catch (err) {
            setError(String(err));
          } finally {
            setBusy(false);
          }
        }}
      >
        <p className="muted">
          Kostenlos und offen. Melde dich bei ListenBrainz an (ein MusicBrainz-Konto reicht), kopiere den Token von deiner
          Einstellungsseite und füge ihn hier ein.
        </p>
        <div className="button-row">
          <input
            className="picker-input"
            placeholder="ListenBrainz-Token einfügen"
            value={token}
            onChange={(e) => setToken(e.target.value)}
            spellCheck={false}
            autoComplete="off"
          />
        </div>
        <div className="button-row">
          <button type="button" className="btn" onClick={() => openExternal(TOKEN_PAGE)}>
            <ExternalLink size={16} /> Token-Seite öffnen
          </button>
          <button type="submit" className="btn primary" disabled={busy || !token.trim()}>
            <LogIn size={16} /> {busy ? "Prüfe …" : "Verbinden"}
          </button>
        </div>
        {(error || status.lastError) && <p className="error">{error ?? status.lastError}</p>}
      </form>
    );
  }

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
          <button className="btn" onClick={async () => setStatus(await listenbrainzDisconnect())}>
            <LogOut size={16} /> Trennen
          </button>
        </div>
      </div>
      <label className="setting-row check">
        <span>
          Scrobbeln
          <small>„Läuft gerade“ beim Start, Scrobble nach der Hälfte oder 4 Minuten. Offline wird gesammelt und später gesendet.</small>
        </span>
        <input type="checkbox" checked={status.scrobbling} onChange={async (e) => setStatus(await listenbrainzSetScrobbling(e.target.checked))} />
      </label>
      {status.lastError && <p className="error">{status.lastError}</p>}
    </div>
  );
}
