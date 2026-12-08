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
}

export const AppContext = createContext<AppActions | null>(null);

export function useApp(): AppActions {
  const ctx = useContext(AppContext);
  if (!ctx) throw new Error("AppContext missing");
  return ctx;
}
