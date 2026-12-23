import { t } from "../i18n";
import { useEffect, useState } from "react";
import { errorText } from "../lib/errors";
import { displayVersion, findUpdate, installUpdate, loadAutoUpdate, type Update } from "../lib/updates";

/** Download/install button with progress; the app restarts when done. */
export function UpdateInstall({ update, onLater }: { update: Update; onLater?: () => void }) {
  const [progress, setProgress] = useState<number | null | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const busy = progress !== undefined && !error;
  return (
    <div className="update-install">
      <span>{t.about.available(displayVersion(update.version))}</span>
      {busy ? (
        <span className="muted">{t.about.downloading(progress === null ? null : Math.round(progress * 100))}</span>
      ) : (
        <div className="button-row">
          <button
            className="btn primary"
            onClick={() => {
              setError(null);
              setProgress(null);
              installUpdate(update, setProgress).catch((e) => setError(errorText(e)));
            }}
          >
            {t.about.install}
          </button>
          {onLater && (
            <button className="btn" onClick={onLater}>
              {t.about.later}
            </button>
          )}
        </div>
      )}
      {error && <span className="muted">{t.about.checkFailed(error)}</span>}
    </div>
  );
}

/** Checks once, a little after startup (release builds only), and offers a newer version. */
export function UpdateBanner() {
  const [update, setUpdate] = useState<Update | null>(null);
  useEffect(() => {
    if (!import.meta.env.PROD || !loadAutoUpdate()) return;
    const timer = setTimeout(() => {
      // Silent: offline or no release yet is not worth a message.
      findUpdate().then(setUpdate, (e) => console.warn("update check:", e));
    }, 8000);
    return () => clearTimeout(timer);
  }, []);
  if (!update) return null;
  return (
    <div className="update-banner" role="status">
      <UpdateInstall update={update} onLater={() => setUpdate(null)} />
    </div>
  );
}
