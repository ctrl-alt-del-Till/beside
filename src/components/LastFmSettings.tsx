import { errorText } from "../lib/errors";
import { t } from "../i18n";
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
    lastfmStatus().then(setStatus, (e) => setError(errorText(e)));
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
            setError(t.scrobble.lfmTimeout);
          }
        } catch (e) {
          clearInterval(poll.current);
          setWaiting(false);
          setError(errorText(e));
        }
      }, POLL_MS);
    } catch (e) {
      setError(errorText(e));
    }
  };

  if (!status) return null;

  if (!status.configured) {
    return (
      <div className="lastfm">
        <p className="muted">
          {t.scrobble.lfmProIntro}{" "}
          <button className="link-btn" onClick={() => openExternal("https://www.last.fm/api/account/create")}>
            last.fm/api/account/create
          </button>{" "}
          {t.scrobble.lfmProIntro2}
        </p>
        <code className="code-block">{status.configPath}</code>
        <pre className="code-block">{`{\n  "api_key": "…",\n  "api_secret": "…"\n}`}</pre>
        <div className="button-row">
          <button className="btn" onClick={() => lastfmOpenConfigFolder().catch((e) => setError(errorText(e)))}>
            <FolderOpen size={16} /> {t.scrobble.openFolder}
          </button>
          <button className="btn primary" onClick={async () => setStatus(await lastfmReload())}>
            <RefreshCw size={16} /> {t.scrobble.reload}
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
            {t.scrobble.lfmWaiting}
          </p>
        ) : (
          <p className="muted">{t.scrobble.lfmIntro}</p>
        )}
        <div className="button-row">
          <button className="btn primary" onClick={signIn} disabled={waiting}>
            <LogIn size={16} /> {waiting ? t.scrobble.lfmWaitingShort : t.scrobble.lfmConnect}
          </button>
        </div>
        {(error || status.lastError) && <p className="error">{error ?? errorText(status.lastError)}</p>}
      </div>
    );
  }

  const setOptions = async (scrobbling: boolean, loveSync: boolean) => setStatus(await lastfmSetOptions(scrobbling, loveSync));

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
          <button className="btn" onClick={async () => setStatus(await lastfmLogout())}>
            <LogOut size={16} /> {t.scrobble.signOut}
          </button>
        </div>
      </div>
      <label className="setting-row check">
        <span>
          {t.scrobble.scrobbling}
          <small>{t.scrobble.scrobblingHint}</small>
        </span>
        <input type="checkbox" checked={status.scrobbling} onChange={(e) => setOptions(e.target.checked, status.loveSync)} />
      </label>
      <label className="setting-row check">
        <span>
          {t.scrobble.loveSync}
          <small>{t.scrobble.loveSyncHint}</small>
        </span>
        <input type="checkbox" checked={status.loveSync} onChange={(e) => setOptions(status.scrobbling, e.target.checked)} />
      </label>
      {status.lastError && <p className="error">{errorText(status.lastError)}</p>}
    </div>
  );
}
