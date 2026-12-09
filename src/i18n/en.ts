import type { Messages } from "./de";

/** English texts. Must have exactly the keys of de.ts (checked by TypeScript). */
export const en: Messages = {
  common: {
    close: "Close",
    cancel: "Cancel",
    remove: "Remove",
    ok: "OK",
    off: "Off",
  },

  topbar: {
    searchPlaceholder: "Artists, albums, tracks, genres, comments …  (Ctrl+F)",
    clearSearch: "Clear search",
    settings: "Settings",
  },

  scan: {
    checking: "Checking library …",
    discovering: (n) => `Finding files … ${n}`,
    reading: (done, total) => `Reading tags … ${done} / ${total}`,
    finishing: "Cleaning up …",
    covers: (done, total) => `Loading covers … ${done} / ${total}`,
  },

  settings: {
    title: "Settings",
    folders: "Music folders",
    pickFolder: "Choose music folder",
    removeFolder: (path) => `Remove ${path}`,
    noFolder: "No folder chosen yet.",
    addFolder: "Add folder",
    rescan: "Rescan",
    rescanFull: "Reread all files",
    rescanFullHint:
      "Also rereads unchanged files, e.g. to pick up ratings from MusicBee. Ratings set in the app are kept.",
    playback: "Playback",
    replayGainHint: "Evens out loudness using the values from the tags.",
    replayGainTrack: "Track",
    replayGainAlbum: "Album",
    appearance: "Appearance",
    language: "Language",
    languageHint: "The interface reloads briefly; playback keeps going.",
    accent: "Accent color",
    themes: { amber: "Amber", pink: "Pink", turquoise: "Turquoise" },
    files: "Files",
    writeBack: "Also write stars and comments from the track list into the files",
    writeBackHint:
      "Otherwise they are kept in the library only. Ratings use the MusicBee format, which foobar2000 and most taggers read too. The tag editor always writes to the files.",
    writeBackHint2:
      "Applies from when you switch it on: anything changed only in the library before goes into the file once you change it again.",
    writeLrc: "Also save synced lyrics as an .lrc file",
    writeLrcHint: "It sits next to the song (same name, .lrc extension). The plain text always goes into the file's tag.",
    library: "Library",
    libraryCounts: (tracks, albums) => `${tracks} tracks · ${albums} albums`,
    lastScan: (added, updated, removed, unchanged, seconds) =>
      `Last scan: ${added} new, ${updated} changed, ${removed} removed, ${unchanged} unchanged in ${seconds} s`,
    lastScanFailed: (n) => `, ${n} unreadable`,
    unreadableFiles: "Unreadable files",
  },
};
