import { useCallback, useEffect, type Dispatch, type SetStateAction } from "react";
import { useApp } from "./app";
import { onRated, rateTrack, setTrackComment, setTrackDanceability, type AlbumRating, type TrackRow } from "./views";

/** Rating, comment and danceability handlers that keep a local track list in sync with the database. */
export function useTrackEdits(
  setTracks: Dispatch<SetStateAction<TrackRow[]>>,
  onAlbumRating?: (rating: AlbumRating, albumId: number) => void,
) {
  const { dataChanged } = useApp();
  const patch = useCallback(
    (id: number, change: Partial<TrackRow>) => setTracks((ts) => ts.map((t) => (t.id === id ? { ...t, ...change } : t))),
    [setTracks],
  );

  // Ratings from anywhere (this list, another view, the player bar) arrive as an event.
  useEffect(
    () =>
      onRated((d) => {
        patch(d.trackId, { rating: d.rating });
        if (d.albumRating && d.albumId !== null && onAlbumRating) onAlbumRating(d.albumRating, d.albumId);
      }),
    [patch, onAlbumRating],
  );

  const onRate = useCallback(
    async (track: TrackRow, stars: number) => {
      await rateTrack(track.id, stars);
      dataChanged();
    },
    [dataChanged],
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
