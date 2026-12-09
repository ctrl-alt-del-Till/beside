import { ExternalLink, LogIn, LogOut } from "lucide-react";
import { useEffect, useState } from "react";
import { t } from "../i18n";
import { DISCOGS_TOKEN_PAGE, discogsConnect, discogsDisconnect, discogsStatus, type DiscogsStatus } from "../lib/discogs";
import { errorText } from "../lib/errors";
import { openExternal } from "../lib/scrobble";

/** Sign-in with a personal Discogs token (used for importing tags). */
export function DiscogsSettings() {
  const [status, setStatus] = useState<DiscogsStatus | null>(null);
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    discogsStatus().then(setStatus, (e) => setError(errorText(e)));
  }, []);

  if (!status) return error ? <p className="error">{error}</p> : null;

  if (!status.user) {
    return (
      <form
        className="lastfm"
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          setError(null);
          try {
            setStatus(await discogsConnect(token));
            setToken("");
          } catch (err) {
            setError(errorText(err));
          } finally {
            setBusy(false);
          }
        }}
      >
        <p className="muted">{t.discogs.intro}</p>
        <div className="button-row">
          <input
            className="picker-input"
            placeholder={t.discogs.tokenPlaceholder}
            value={token}
            onChange={(e) => setToken(e.target.value)}
            spellCheck={false}
            autoComplete="off"
          />
        </div>
        <div className="button-row">
          <button type="button" className="btn" onClick={() => openExternal(DISCOGS_TOKEN_PAGE)}>
            <ExternalLink size={16} /> {t.discogs.openTokenPage}
          </button>
          <button type="submit" className="btn primary" disabled={busy || !token.trim()}>
            <LogIn size={16} /> {busy ? t.scrobble.checking : t.scrobble.connect}
          </button>
        </div>
        {error && <p className="error">{error}</p>}
      </form>
    );
  }

  return (
    <div className="lastfm">
      <div className="setting-row">
        <span>
          {t.scrobble.connectedAs} <strong>{status.user}</strong>
          <small>{t.discogs.connectedHint}</small>
        </span>
        <button className="btn" onClick={async () => setStatus(await discogsDisconnect())}>
          <LogOut size={16} /> {t.scrobble.disconnect}
        </button>
      </div>
    </div>
  );
}
