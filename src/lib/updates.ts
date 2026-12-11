import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

/** Automatic update check at startup (default on). Stored per device, like the other UI options. */
const STORAGE = "ui.autoUpdate";

export const loadAutoUpdate = () => localStorage.getItem(STORAGE) !== "0";
export const saveAutoUpdate = (on: boolean) => localStorage.setItem(STORAGE, on ? "1" : "0");

/**
 * Asks GitHub for a newer signed release; null when this is the newest, or when there is no
 * published release with a `latest.json` yet (GitHub answers 404, the plugin calls that
 * "Could not fetch a valid release JSON from the remote").
 * Throws "offline" when GitHub cannot be reached.
 */
export async function findUpdate(): Promise<Update | null> {
  try {
    return await check({ timeout: 15_000 });
  } catch (e) {
    const msg = String(e);
    if (/valid release JSON/i.test(msg)) return null;
    if (/error sending request|timed out|dns|connect/i.test(msg)) throw new Error("offline");
    throw e;
  }
}

/** Downloads and installs the update (progress 0–1, or null while the size is unknown), then restarts. */
export async function installUpdate(update: Update, onProgress: (fraction: number | null) => void) {
  let total = 0;
  let done = 0;
  await update.downloadAndInstall((e) => {
    if (e.event === "Started") total = e.data.contentLength ?? 0;
    else if (e.event === "Progress") {
      done += e.data.chunkLength;
      onProgress(total ? done / total : null);
    }
  });
  await relaunch();
}

export type { Update };
