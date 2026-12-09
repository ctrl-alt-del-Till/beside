import { createContext, useContext, useEffect, useState } from "react";
import { getQueue, type PlayableTrack, type PlayerState } from "./player";

export interface QueueState {
  /** The whole queue: played, current and upcoming tracks. */
  tracks: PlayableTrack[];
  /** Index of the current track, null when nothing was started. */
  index: number | null;
  /** Ids of the tracks still to come. */
  upcoming: Set<number>;
  open: boolean;
  setOpen: (open: boolean) => void;
}

/** Loads the queue whenever the player reports a change of it. */
export function useQueue(player: PlayerState | null): QueueState {
  const [tracks, setTracks] = useState<PlayableTrack[]>([]);
  const [open, setOpen] = useState(false);
  const rev = player?.queueRev;
  useEffect(() => {
    if (rev === undefined) return;
    let alive = true;
    getQueue().then((q) => alive && setTracks(q), console.error);
    return () => {
      alive = false;
    };
  }, [rev]);
  const index = player?.index ?? null;
  const upcoming = new Set(tracks.slice(index === null ? 0 : index + 1).map((t) => t.id));
  return { tracks, index, upcoming, open, setOpen };
}

export const QueueContext = createContext<QueueState | null>(null);

export function useQueueContext(): QueueState | null {
  return useContext(QueueContext);
}
