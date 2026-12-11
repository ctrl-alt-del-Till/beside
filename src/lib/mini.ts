import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

/** True in the mini player window (same page, other window label). */
export const isMiniWindow = () => {
  try {
    return getCurrentWebviewWindow().label === "mini";
  } catch {
    return false; // demo page outside Tauri
  }
};

export const openMiniPlayer = () => invoke("mini_player_open");
export const closeMiniPlayer = () => invoke("mini_player_close");
export const miniOnTop = () => invoke<boolean>("mini_player_on_top");
export const setMiniOnTop = (on: boolean) => invoke("mini_player_set_on_top", { on });
export const quitApp = () => invoke("app_quit");
