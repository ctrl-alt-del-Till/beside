import { LogIn, LogOut, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { locale, t } from "../i18n";
import { errorText } from "../lib/errors";
import { formatCount } from "../lib/library";
import {
  navidromeConnect,
  navidromeDisconnect,
  navidromeStatus,
  navidromeSync,
  onNavidromeSynced,
  type NavidromeStatus,
} from "../lib/navidrome";

/** Navidrome as a second source (Subsonic API): play only. */
export function NavidromeSettings() {
  const [status, setStatus] = useState<NavidromeStatus | null>(null);
  const [url, setUrl] = useState("");
  const [user, setUser] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const load = () => navidromeStatus().then(setStatus, (e) => setError(errorText(e)));
    load();
    const unlisten = onNavidromeSynced(() => {
      setSyncing(false);
      load();
    });
    return () => void unlisten.then((f) => f());
  }, []);

  if (!status) return error ? <p className="error">{error}</p> : null;

  if (!status.url) {
    return (
      <form
        className="lastfm"
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          setError(null);
          try {
            setStatus(await navidromeConnect(url, user, password));
            setPassword("");
            setSyncing(true);
          } catch (err) {
            setError(errorText(err));
          } finally {
            setBusy(false);
          }
        }}
      >
        <p className="muted">{t.navidrome.intro}</p>
        <div className="navidrome-fields">
          <input
            className="picker-input"
            placeholder={t.navidrome.urlPlaceholder}
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            spellCheck={false}
            autoComplete="url"
          />
          <input
            className="picker-input"
            placeholder={t.navidrome.user}
            value={user}
            onChange={(e) => setUser(e.target.value)}
            spellCheck={false}
            autoComplete="username"
          />
          <input
            className="picker-input"
            type="password"
            placeholder={t.navidrome.password}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="current-password"
          />
        </div>
        <div className="button-row">
          <button type="submit" className="btn primary" disabled={busy || !url.trim() || !user.trim() || !password}>
            <LogIn size={16} /> {busy ? t.scrobble.checking : t.scrobble.connect}
          </button>
        </div>
        <small className="muted">{t.navidrome.passwordHint}</small>
        {error && <p className="error">{error}</p>}
      </form>
    );
  }

  const last = status.lastSync ? new Date(status.lastSync * 1000).toLocaleString(locale) : null;
  return (
    <div className="lastfm">
      <div className="setting-row">
        <span>
          {t.scrobble.connectedAs} <strong>{status.user}</strong>
          <small className="navidrome-url">{status.url}</small>
        </span>
        <button
          className="btn"
          onClick={async () => {
            if (!window.confirm(t.navidrome.disconnectConfirm)) return;
            try {
              setStatus(await navidromeDisconnect());
            } catch (err) {
              setError(errorText(err));
            }
          }}
        >
          <LogOut size={16} /> {t.scrobble.disconnect}
        </button>
      </div>
      <div className="setting-row">
        <span>
          {t.navidrome.counts(formatCount(status.tracks), formatCount(status.linked))}
          <small>{syncing ? t.navidrome.syncing : last ? t.navidrome.lastSync(last) : t.navidrome.notSynced}</small>
        </span>
        <button
          className="btn"
          disabled={syncing}
          onClick={async () => {
            setError(null);
            try {
              await navidromeSync();
              setSyncing(true);
            } catch (err) {
              setError(errorText(err));
            }
          }}
        >
          <RefreshCw size={16} className={syncing ? "spin" : undefined} /> {t.navidrome.syncNow}
        </button>
      </div>
      <small className="muted">{t.navidrome.hint}</small>
      {(error || status.error) && <p className="error">{error ?? errorText(status.error)}</p>}
    </div>
  );
}
