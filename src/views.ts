import type { LucideIcon } from "lucide-react";
import { BarChart3, Disc3, Folder, Mic2, Music, Tags } from "lucide-react";

export type ViewId = "albums" | "artists" | "tracks" | "genres" | "folders" | "stats";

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
  { id: "stats", icon: BarChart3 },
];
