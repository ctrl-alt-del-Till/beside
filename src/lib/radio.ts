import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import type { PlayableTrack } from "./player";

export interface Station {
  id: number;
  name: string;
  url: string;
  uuid: string | null;
  homepage: string | null;
  country: string | null;
  tags: string | null;
  codec: string | null;
  bitrate: number | null;
  /** Cover cache key of the logo. */
  logo: string | null;
}

export interface SearchHit extends Station {
  favicon: string | null;
  votes: number;
  /** BeSide can decode it (not HE-AAC, not HLS). */
  supported: boolean;
}

export const radioList = () => invoke<Station[]>("radio_list");
export const radioSearch = (query: string, tag: string | null, country: string | null) =>
  invoke<SearchHit[]>("radio_search", { query, tag, country });
export const radioAdd = (station: Omit<Station, "id" | "logo"> & { id?: number; logo?: string | null }, favicon: string | null) =>
  invoke<Station>("radio_add", { station: { id: 0, logo: null, ...station }, favicon });
export const radioRemove = (id: number) => invoke("radio_remove", { id });
export const radioRename = (id: number, name: string) => invoke("radio_rename", { id, name });
export const radioPlay = (id: number) => invoke("radio_play", { id });

/** Station id of a playing radio track (see `radio::track_id`). */
export const stationOf = (track: PlayableTrack | null) => (track?.live ? -2_000_000_000 - track.id : null);

/** The "StreamTitle" a live station sends, if any. */
export function useStreamTitle(track: PlayableTrack | null): string | null {
  const [title, setTitle] = useState<string | null>(null);
  const id = track?.live ? track.id : null;
  useEffect(() => {
    setTitle(null);
    if (id === null) return;
    let alive = true;
    invoke<string | null>("radio_now_title", { trackId: id }).then((t) => alive && t && setTitle(t), console.error);
    const un = listen<{ trackId: number; title: string }>("radio://title", (e) => {
      if (e.payload.trackId === id) setTitle(e.payload.title);
    });
    return () => {
      alive = false;
      un.then((f) => f());
    };
  }, [id]);
  return title;
}

/** Lines to show for a track: for radio the song from the stream on top, the station below. */
export function displayLines(track: PlayableTrack | null, streamTitle: string | null, liveLabel: string) {
  if (!track?.live) return { title: track?.title ?? null, artist: track?.artist ?? null };
  return streamTitle ? { title: streamTitle, artist: track.title } : { title: track.title, artist: liveLabel };
}
