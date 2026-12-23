import { Channel, invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { t } from "../i18n";

/** Automatic update check at startup (default on). Stored per device, like the other UI options. */
const STORAGE = "ui.autoUpdate";
/** Beta channel (default off): also offers beta versions (src-tauri/src/updates.rs). */
const STORAGE_BETA = "ui.updateBeta";

export const loadAutoUpdate = () => localStorage.getItem(STORAGE) !== "0";
export const saveAutoUpdate = (on: boolean) => localStorage.setItem(STORAGE, on ? "1" : "0");
export const loadBeta = () => localStorage.getItem(STORAGE_BETA) === "1";
export const saveBeta = (on: boolean) => localStorage.setItem(STORAGE_BETA, on ? "1" : "0");

export interface Update {
  version: string;
  currentVersion: string;
}

/**
 * Betas are numbered "1.1.0-2" (the MSI installer only takes numbers after the dash);
 * shown as "1.1.0 Beta 2".
 */
export function displayVersion(v: string): string {
  const m = /^(\d+\.\d+\.\d+)-(\d+)$/.exec(v);
  return m ? t.about.betaVersion(m[1], Number(m[2])) : v;
}

export const isBetaVersion = (v: string) => /^\d+\.\d+\.\d+-\d+$/.test(v);

/**
 * Asks GitHub for a newer signed version in the chosen channel; null when this is the newest,
 * or when the channel has no published release yet. Throws "offline" when GitHub cannot be reached.
 */
export async function findUpdate(beta = loadBeta()): Promise<Update | null> {
  try {
    return await invoke<Update | null>("update_check", { beta });
  } catch (e) {
    if (e === "offline") throw new Error("offline");
    throw e;
  }
}

/** Downloads and installs the update just found (progress 0–1, or null while the size is unknown), then restarts. */
export async function installUpdate(_update: Update, onProgress: (fraction: number | null) => void) {
  const onProgressChannel = new Channel<{ done: number; total: number | null }>();
  onProgressChannel.onmessage = ({ done, total }) => onProgress(total ? done / total : null);
  await invoke("update_install", { onProgress: onProgressChannel });
  await relaunch();
}
