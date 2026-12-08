import type { LucideIcon } from "lucide-react";
import { Disc3, Folder, ListMusic, Mic2, Music, Tags } from "lucide-react";

export type ViewId = "albums" | "artists" | "tracks" | "genres" | "folders";

export interface ViewDef {
  id: ViewId;
  label: string;
  icon: LucideIcon;
  emptyHint: string;
}

export const LIBRARY_VIEWS: ViewDef[] = [
  { id: "albums", label: "Alben", icon: Disc3, emptyHint: "Noch keine Alben. Füge in den Einstellungen einen Musikordner hinzu." },
  { id: "artists", label: "Künstler", icon: Mic2, emptyHint: "Noch keine Künstler in der Bibliothek." },
  { id: "tracks", label: "Titel", icon: Music, emptyHint: "Noch keine Titel in der Bibliothek." },
  { id: "genres", label: "Genres", icon: Tags, emptyHint: "Noch keine Genres in der Bibliothek." },
  { id: "folders", label: "Ordner", icon: Folder, emptyHint: "Noch keine Musikordner ausgewählt." },
];

export const PLAYLIST_ICON = ListMusic;
