import { errorText } from "../lib/errors";
import { t } from "../i18n";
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
    listenbrainzStatus().then(setStatus, (e) => setError(errorText(e)));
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
            setError(errorText(err));
          } finally {
            setBusy(false);
          }
        }}
      >
        <p className="muted">
          {t.scrobble.lbIntro}
        </p>
        <div className="button-row">
          <input
            className="picker-input"
            placeholder={t.scrobble.lbTokenPlaceholder}
            value={token}
            onChange={(e) => setToken(e.target.value)}
            spellCheck={false}
            autoComplete="off"
          />
        </div>
        <div className="button-row">
          <button type="button" className="btn" onClick={() => openExternal(TOKEN_PAGE)}>
            <ExternalLink size={16} /> {t.scrobble.lbOpenTokenPage}
          </button>
          <button type="submit" className="btn primary" disabled={busy || !token.trim()}>
            <LogIn size={16} /> {busy ? t.scrobble.checking : t.scrobble.connect}
          </button>
        </div>
        {(error || status.lastError) && <p className="error">{error ?? errorText(status.lastError)}</p>}
      </form>
    );
  }

  return (
    <div className="lastfm">
      <div className="setting-row">
        <span>
          {t.scrobble.connectedAs} <strong>{status.user}</strong>
          <small>
            {status.pending > 0 ? t.scrobble.pending(status.pending) : t.scrobble.allSent}
          </small>
        </span>
        <div className="button-row">
          {status.pending > 0 && (
            <button className="btn" onClick={() => scrobbleFlush()} title={t.scrobble.sendNow}>
              <RefreshCw size={16} />
            </button>
          )}
          <button className="btn" onClick={async () => setStatus(await listenbrainzDisconnect())}>
            <LogOut size={16} /> {t.scrobble.disconnect}
          </button>
        </div>
      </div>
      <label className="setting-row check">
        <span>
          {t.scrobble.scrobbling}
          <small>{t.scrobble.scrobblingHint}</small>
        </span>
        <input type="checkbox" checked={status.scrobbling} onChange={async (e) => setStatus(await listenbrainzSetScrobbling(e.target.checked))} />
      </label>
      {status.lastError && <p className="error">{errorText(status.lastError)}</p>}
    </div>
  );
}
