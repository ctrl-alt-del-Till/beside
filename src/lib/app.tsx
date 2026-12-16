import { createContext, useContext } from "react";

/** What the app offers to deeply nested components: navigation and playlist actions. */
export interface AppActions {
  openAlbum: (albumId: number) => void;
  openArtist: (name: string) => void;
  openPlaylist: (id: number) => void;
  /** Opens the "add to playlist" picker for these tracks. */
  addToPlaylist: (trackIds: number[]) => void;
  /** Adds directly to a known playlist (asks about duplicates first). */
  addToPlaylistDirect: (playlistId: number, trackIds: number[]) => void;
  toast: (message: string) => void;
  /** Re-reads the playlist tree (after creating a playlist outside the sidebar). */
  refreshPlaylists: () => void;
  /** Opens the smart playlist editor: for a new one (optionally prefilled) or to edit `id`. */
  editSmart: (init?: { id?: number; name?: string; rules?: import("./smart").SmartRules }) => void;
  /** Opens the tag editor for these tracks. */
  editTags: (tracks: import("./views").TrackRow[]) => void;
  /** Looks up lyrics for these tracks and offers to write them into the files. */
  findLyrics: (tracks: import("./views").TrackRow[]) => void;
  /** Looks for a cover in the Cover Art Archive for these tracks (one song or one album). */
  findCover: (tracks: import("./views").TrackRow[]) => void;
  /** Imports tags from Discogs for these tracks (after a comparison). */
  findDiscogs: (tracks: import("./views").TrackRow[]) => void;
  /** Ratings, comments or play counts changed: smart playlists may need to update. */
  dataChanged: () => void;
}

export const AppContext = createContext<AppActions | null>(null);

export function useApp(): AppActions {
  const ctx = useContext(AppContext);
  if (!ctx) throw new Error("AppContext missing");
  return ctx;
}
