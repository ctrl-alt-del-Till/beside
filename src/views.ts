import type { LucideIcon } from "lucide-react";
import { Disc3, Folder, ListMusic, Mic2, Music, Tags } from "lucide-react";

export type ViewId = "albums" | "artists" | "tracks" | "genres" | "folders";

export interface ViewDef {
  id: ViewId;
  icon: LucideIcon;
}

export const LIBRARY_VIEWS: ViewDef[] = [
  { id: "albums", icon: Disc3 },
  { id: "artists", icon: Mic2 },
  { id: "tracks", icon: Music },
  { id: "genres", icon: Tags },
  { id: "folders", icon: Folder },
];

export const PLAYLIST_ICON = ListMusic;
