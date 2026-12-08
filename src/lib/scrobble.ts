import { invoke } from "@tauri-apps/api/core";

export interface LastFmStatus {
  configured: boolean;
  configPath: string;
  user: string | null;
  pending: number;
  scrobbling: boolean;
  loveSync: boolean;
  lastError: string | null;
}

export const lastfmStatus = () => invoke<LastFmStatus>("lastfm_status");
export const lastfmReload = () => invoke<LastFmStatus>("lastfm_reload");
export const lastfmBeginAuth = () => invoke<string>("lastfm_begin_auth");
export const lastfmFinishAuth = (token: string) => invoke<string | null>("lastfm_finish_auth", { token });
export const lastfmLogout = () => invoke<LastFmStatus>("lastfm_logout");
export const lastfmSetOptions = (scrobbling: boolean, loveSync: boolean) =>
  invoke<LastFmStatus>("lastfm_set_options", { scrobbling, loveSync });
export const lastfmOpenConfigFolder = () => invoke("lastfm_open_config_folder");
export const scrobbleFlush = () => invoke("scrobble_flush");
export const openExternal = (url: string) => invoke("open_external", { url });

export interface ListenBrainzStatus {
  user: string | null;
  pending: number;
  scrobbling: boolean;
  lastError: string | null;
}

export const listenbrainzStatus = () => invoke<ListenBrainzStatus>("listenbrainz_status");
export const listenbrainzConnect = (token: string) => invoke<ListenBrainzStatus>("listenbrainz_connect", { token });
export const listenbrainzDisconnect = () => invoke<ListenBrainzStatus>("listenbrainz_disconnect");
export const listenbrainzSetScrobbling = (scrobbling: boolean) => invoke<ListenBrainzStatus>("listenbrainz_set_scrobbling", { scrobbling });
