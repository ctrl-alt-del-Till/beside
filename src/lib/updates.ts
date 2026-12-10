import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

/** Automatic update check at startup (default on). Stored per device, like the other UI options. */
const STORAGE = "ui.autoUpdate";

export const loadAutoUpdate = () => localStorage.getItem(STORAGE) !== "0";
export const saveAutoUpdate = (on: boolean) => localStorage.setItem(STORAGE, on ? "1" : "0");

/** Asks GitHub for a newer signed release; null when this is the newest. */
export const findUpdate = (): Promise<Update | null> => check({ timeout: 15_000 });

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
