import { useCallback, type Dispatch, type SetStateAction } from "react";
import { rateTrack, setTrackComment, type AlbumRating, type TrackRow } from "./views";

/** Rating and comment handlers that keep a local track list in sync with the database. */
export function useTrackEdits(
  setTracks: Dispatch<SetStateAction<TrackRow[]>>,
  onAlbumRating?: (rating: AlbumRating) => void,
) {
  const patch = useCallback(
    (id: number, change: Partial<TrackRow>) => setTracks((ts) => ts.map((t) => (t.id === id ? { ...t, ...change } : t))),
    [setTracks],
  );

  const onRate = useCallback(
    async (track: TrackRow, stars: number) => {
      const change = await rateTrack(track.id, stars);
      patch(track.id, { rating: change.rating });
      if (change.albumRating && onAlbumRating) onAlbumRating(change.albumRating);
    },
    [patch, onAlbumRating],
  );

  const onComment = useCallback(
    async (track: TrackRow, text: string) => {
      const saved = await setTrackComment(track.id, text);
      patch(track.id, { comment: saved });
    },
    [patch],
  );

  return { onRate, onComment };
}
