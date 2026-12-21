import { useCallback, type Dispatch, type SetStateAction } from "react";
import { useApp } from "./app";
import { rateTrack, setTrackComment, setTrackDanceability, type AlbumRating, type TrackRow } from "./views";

/** Rating, comment and danceability handlers that keep a local track list in sync with the database. */
export function useTrackEdits(
  setTracks: Dispatch<SetStateAction<TrackRow[]>>,
  onAlbumRating?: (rating: AlbumRating) => void,
) {
  const { dataChanged } = useApp();
  const patch = useCallback(
    (id: number, change: Partial<TrackRow>) => setTracks((ts) => ts.map((t) => (t.id === id ? { ...t, ...change } : t))),
    [setTracks],
  );

  const onRate = useCallback(
    async (track: TrackRow, stars: number) => {
      const change = await rateTrack(track.id, stars);
      patch(track.id, { rating: change.rating });
      if (change.albumRating && onAlbumRating) onAlbumRating(change.albumRating);
      dataChanged();
    },
    [patch, onAlbumRating, dataChanged],
  );

  const onComment = useCallback(
    async (track: TrackRow, text: string) => {
      const saved = await setTrackComment(track.id, text);
      patch(track.id, { comment: saved });
      dataChanged();
    },
    [patch, dataChanged],
  );

  const onDance = useCallback(
    async (track: TrackRow, value: number | null) => {
      const saved = await setTrackDanceability(track.id, value);
      patch(track.id, { danceability: saved.danceability, danceabilityManual: saved.manual });
      dataChanged();
    },
    [patch, dataChanged],
  );

  return { onRate, onComment, onDance };
}
