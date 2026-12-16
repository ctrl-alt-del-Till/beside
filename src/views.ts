import type { LucideIcon } from "lucide-react";
import { BarChart3, Copy, Disc3, Folder, Mic2, Music, Radio, Stethoscope, Tags } from "lucide-react";

export type ViewId = "albums" | "artists" | "tracks" | "genres" | "folders" | "radio" | "stats" | "duplicates" | "doctor";

export interface ViewDef {
  id: ViewId;
  icon: LucideIcon;
  /** Only listed in the sidebar while there is something to show (duplicates). */
  optional?: boolean;
}

export const LIBRARY_VIEWS: ViewDef[] = [
  { id: "albums", icon: Disc3 },
  { id: "artists", icon: Mic2 },
  { id: "tracks", icon: Music },
  { id: "genres", icon: Tags },
  { id: "folders", icon: Folder },
  { id: "radio", icon: Radio },
  { id: "stats", icon: BarChart3 },
  { id: "duplicates", icon: Copy, optional: true },
  { id: "doctor", icon: Stethoscope, optional: true },
];
