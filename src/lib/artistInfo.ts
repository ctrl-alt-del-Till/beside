import { invoke } from "@tauri-apps/api/core";

export interface ArtistMember {
  name: string;
  begin: string | null;
  end: string | null;
}

export interface ArtistLink {
  kind: string;
  url: string;
}

export interface ArtistInfo {
  mbid: string | null;
  kind: string | null;
  country: string | null;
  area: string | null;
  begin: string | null;
  end: string | null;
  disambiguation: string | null;
  genres: string[];
  members: ArtistMember[];
  links: ArtistLink[];
  bio: { text: string; url: string; source: "wikipedia" | "discogs"; lang: string } | null;
  image: string | null;
  fetchedAt: number;
}

export const artistInfo = (name: string, lang: string, refresh = false) => invoke<ArtistInfo>("artist_info", { name, lang, refresh });
export const artistOpenLink = (name: string, url: string) => invoke("artist_open_link", { name, url });
