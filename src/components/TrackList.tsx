import { useMemo, useState, type Dispatch, type SetStateAction } from "react";
import { playTracks } from "../lib/player";
import { useTrackEdits } from "../lib/useTrackEdits";
import type { AlbumRating, TrackRow } from "../lib/views";
import { TrackDetail } from "./TrackDetail";
import { TrackTable, type ColumnId } from "./TrackTable";

const ALL: ColumnId[] = ["no", "title", "artist", "album", "duration", "rating", "genre", "comment", "quality", "year", "bpm", "key", "plays"];

interface Props {
  tracks: TrackRow[];
  setTracks: Dispatch<SetStateAction<TrackRow[]>>;
  storageKey: string;
  playingTrackId: number | null;
  columns?: ColumnId[];
  defaultHidden?: ColumnId[];
  discHeaders?: boolean;
  onAlbumRating?: (rating: AlbumRating) => void;
}

/** Track table with selection, playback, editing and the detail panel for one selected track. */
export function TrackList({ tracks, setTracks, storageKey, playingTrackId, columns = ALL, defaultHidden, discHeaders, onAlbumRating }: Props) {
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const { onRate, onComment } = useTrackEdits(setTracks, onAlbumRating);

  const detail = useMemo(() => {
    if (selected.size !== 1) return null;
    const [id] = selected;
    return tracks.find((t) => t.id === id) ?? null;
  }, [tracks, selected]);

  return (
    <div className={`track-list${detail ? " with-detail" : ""}`}>
      <div className="track-list-main">
        <TrackTable
          tracks={tracks}
          columns={columns}
          defaultHidden={defaultHidden}
          storageKey={storageKey}
          playingTrackId={playingTrackId}
          discHeaders={discHeaders}
          selected={selected}
          onSelect={setSelected}
          onPlay={(ordered, index) => playTracks(ordered.map((t) => t.id), index)}
          onRate={onRate}
          onComment={onComment}
        />
      </div>
      {detail && <TrackDetail track={detail} />}
    </div>
  );
}
