import { t } from "../i18n";
import { getVersion } from "@tauri-apps/api/app";
import { X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import licenses from "../generated/licenses.json";
import { Logo } from "./Logo";
import { openExternal } from "../lib/scrobble";
import { errorText } from "../lib/errors";
import { displayVersion, findUpdate, isBetaVersion, loadAutoUpdate, loadBeta, saveAutoUpdate, saveBeta, type Update } from "../lib/updates";
import { ConfirmDialog } from "./Dialogs";
import { UpdateInstall } from "./UpdateBanner";
import { keepOpenWhileOverlay } from "../lib/modal";

const REPO = "https://github.com/ctrl-alt-del-Till/beside";

interface Pkg {
  name: string;
  version: string;
  license: string;
}

/** Version, updates, data sources and the licenses of everything that ships with the app. */
export function AboutDialog({ onClose }: { onClose: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  const [version, setVersion] = useState("");
  useEffect(() => {
    ref.current?.showModal();
    getVersion().then(setVersion, console.error);
  }, []);

  const sources: { name: string; url: string; text: string }[] = [
    { name: "MusicBrainz", url: "https://musicbrainz.org/", text: t.about.srcMusicBrainz },
    { name: "ListenBrainz", url: "https://listenbrainz.org/", text: t.about.srcListenBrainz },
    { name: "Last.fm", url: "https://www.last.fm/", text: t.about.srcLastfm },
    { name: "Wikipedia", url: "https://creativecommons.org/licenses/by-sa/4.0/", text: t.about.srcWikipedia },
    { name: "Wikidata", url: "https://www.wikidata.org/", text: t.about.srcWikidata },
    { name: "Discogs", url: "https://www.discogs.com/", text: t.about.srcDiscogs },
    { name: "LRCLIB", url: "https://lrclib.net/", text: t.about.srcLrclib },
    { name: "Cover Art Archive", url: "https://coverartarchive.org/", text: t.about.srcCaa },
    { name: "radio-browser.info", url: "https://www.radio-browser.info/", text: t.about.srcRadio },
    { name: "AutoEq", url: "https://github.com/jaakkopasanen/AutoEq", text: t.about.srcAutoEq },
  ];

  return (
    <dialog ref={ref} className="dialog about-dialog" onClose={onClose} onCancel={keepOpenWhileOverlay} onClick={(e) => e.target === ref.current && onClose()}>
      <div className="dialog-header">
        <h2>{t.about.title}</h2>
        <button className="icon-btn" onClick={onClose} aria-label={t.common.close}>
          <X size={18} />
        </button>
      </div>

      <section className="settings-section about-head">
        <Logo size={56} />
        <div>
          <div className="about-name">BeSide</div>
          <div className="muted">{version && t.about.version(displayVersion(version))} · {t.about.tagline}</div>
          <div className="muted">{t.about.copyright}</div>
          <button className="link-btn" onClick={() => openExternal(REPO)}>
            {t.about.project}
          </button>
        </div>
      </section>

      <section className="settings-section">
        <h3>{t.about.updates}</h3>
        <UpdateSettings version={version} />
      </section>

      <section className="settings-section">
        <h3>{t.about.sources}</h3>
        <dl className="about-sources">
          {sources.map((s) => (
            <div key={s.name}>
              <dt>
                <button className="link-btn" onClick={() => openExternal(s.url)}>
                  {s.name}
                </button>
              </dt>
              <dd>{s.text}</dd>
            </div>
          ))}
        </dl>
      </section>

      <section className="settings-section">
        <h3>{t.about.licenses}</h3>
        <LicenseList />
      </section>
    </dialog>
  );
}

function UpdateSettings({ version }: { version: string }) {
  const [auto, setAuto] = useState(loadAutoUpdate);
  const [beta, setBeta] = useState(loadBeta);
  const [confirmBeta, setConfirmBeta] = useState(false);
  const [state, setState] = useState<{ kind: "idle" | "checking" | "current" } | { kind: "found"; update: Update } | { kind: "error"; text: string }>({ kind: "idle" });

  const checkNow = async (channelBeta = beta) => {
    setState({ kind: "checking" });
    try {
      const update = await findUpdate(channelBeta);
      setState(update ? { kind: "found", update } : { kind: "current" });
    } catch (e) {
      const offline = e instanceof Error && e.message === "offline";
      setState({ kind: "error", text: offline ? t.about.offline : errorText(e) });
    }
  };

  return (
    <>
      <label className="setting-row check">
        <span>
          {t.about.autoUpdate}
          <small>{t.about.autoUpdateHint}</small>
        </span>
        <input
          type="checkbox"
          checked={auto}
          onChange={(e) => {
            setAuto(e.target.checked);
            saveAutoUpdate(e.target.checked);
          }}
        />
      </label>
      <label className="setting-row check">
        <span>
          {t.about.beta}
          <small>{t.about.betaHint}</small>
          {!beta && isBetaVersion(version) && <small>{t.about.betaStays(displayVersion(version))}</small>}
        </span>
        <input
          type="checkbox"
          checked={beta}
          onChange={(e) => {
            if (e.target.checked) {
              setConfirmBeta(true);
            } else {
              setBeta(false);
              saveBeta(false);
              setState({ kind: "idle" });
            }
          }}
        />
      </label>
      {confirmBeta && (
        <ConfirmDialog
          title={t.about.betaConfirmTitle}
          onCancel={() => setConfirmBeta(false)}
          buttons={[
            { label: t.common.cancel, onClick: () => setConfirmBeta(false) },
            {
              label: t.about.betaConfirm,
              danger: true,
              onClick: () => {
                setConfirmBeta(false);
                setBeta(true);
                saveBeta(true);
                checkNow(true);
              },
            },
          ]}
        >
          {t.about.betaWarning.map((p) => (
            <p key={p}>{p}</p>
          ))}
        </ConfirmDialog>
      )}
      {state.kind === "found" ? (
        <UpdateInstall update={state.update} />
      ) : (
        <div className="button-row">
          <button className="btn" onClick={() => checkNow()} disabled={state.kind === "checking"}>
            {state.kind === "checking" ? t.about.checking : t.about.checkNow}
          </button>
          {state.kind === "current" && <span className="muted">{t.about.upToDate}</span>}
          {state.kind === "error" && <span className="muted">{t.about.checkFailed(state.text)}</span>}
        </div>
      )}
    </>
  );
}

/** The full third-party license texts (public/third-party-licenses.txt, made by scripts/licenses.mjs). */
function LicenseTexts() {
  const [text, setText] = useState<string | null | undefined>(undefined);
  const [open, setOpen] = useState(false);
  const toggle = () => {
    setOpen((o) => !o);
    if (text === undefined) {
      fetch("third-party-licenses.txt")
        .then((r) => (r.ok ? r.text() : null))
        .then((s) => setText(s && !s.trimStart().startsWith("<") ? s : null), () => setText(null));
    }
  };
  return (
    <>
      <button className="btn" onClick={toggle}>
        {open ? t.about.hideTexts : t.about.showTexts}
      </button>
      {open && text === null && <p className="muted">{t.about.textsMissing}</p>}
      {open && text && <pre className="license-texts">{text}</pre>}
    </>
  );
}

function LicenseList() {
  const [filter, setFilter] = useState("");
  const all: (Pkg & { kind: string })[] = useMemo(
    () => [...licenses.rust.map((p) => ({ ...p, kind: "Rust" })), ...licenses.npm.map((p) => ({ ...p, kind: "npm" }))],
    [],
  );
  const f = filter.trim().toLowerCase();
  const shown = f ? all.filter((p) => p.name.toLowerCase().includes(f) || p.license.toLowerCase().includes(f)) : all;
  return (
    <>
      <p className="muted">{t.about.licensesHint(licenses.rust.length, licenses.npm.length)}</p>
      <p className="muted">{t.about.builtWith}</p>
      <input className="picker-input" placeholder={t.about.filter} value={filter} onChange={(e) => setFilter(e.target.value)} />
      <p className="muted">{t.about.packages(shown.length)}</p>
      <ul className="license-list">
        {shown.map((p) => (
          <li key={`${p.kind}:${p.name}@${p.version}`}>
            <span className="license-name">{p.name}</span>
            <span className="muted">{p.version}</span>
            <span className="license-id">{p.license}</span>
          </li>
        ))}
      </ul>
      <LicenseTexts />
    </>
  );
}
