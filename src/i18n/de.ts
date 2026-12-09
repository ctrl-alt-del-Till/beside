/**
 * German texts (reference dictionary). UI texts are gendered with a colon: „Künstler:in“.
 * Functions take the values that go into the text; numbers arrive already formatted.
 */
export const de = {
  common: {
    close: "Schließen",
    cancel: "Abbrechen",
    remove: "Entfernen",
    ok: "OK",
    off: "Aus",
  },

  topbar: {
    searchPlaceholder: "Künstler:innen, Alben, Titel, Genres, Kommentare …  (Strg+F)",
    clearSearch: "Suche leeren",
    settings: "Einstellungen",
  },

  scan: {
    checking: "Bibliothek wird geprüft …",
    discovering: (n: string) => `Suche Dateien … ${n}`,
    reading: (done: string, total: string) => `Lese Tags … ${done} / ${total}`,
    finishing: "Räume auf …",
    covers: (done: string, total: string) => `Lade Cover … ${done} / ${total}`,
  },

  settings: {
    title: "Einstellungen",
    folders: "Musikordner",
    pickFolder: "Musikordner wählen",
    removeFolder: (path: string) => `${path} entfernen`,
    noFolder: "Noch kein Ordner ausgewählt.",
    addFolder: "Ordner hinzufügen",
    rescan: "Neu einlesen",
    rescanFull: "Alle Dateien neu lesen",
    rescanFullHint:
      "Liest auch unveränderte Dateien neu, z. B. um Bewertungen aus MusicBee zu übernehmen. Bewertungen aus der App bleiben erhalten.",
    playback: "Wiedergabe",
    replayGainHint: "Gleicht die Lautstärke über die Werte aus den Tags an.",
    replayGainTrack: "Track",
    replayGainAlbum: "Album",
    appearance: "Darstellung",
    language: "Sprache",
    languageHint: "Die Oberfläche lädt dabei kurz neu, die Wiedergabe läuft weiter.",
    accent: "Akzentfarbe",
    themes: { amber: "Bernstein", pink: "Pink", turquoise: "Türkis" },
    files: "Dateien",
    writeBack: "Sterne und Kommentare aus der Trackliste auch in die Dateien schreiben",
    writeBackHint:
      "Sonst liegen sie nur in der Bibliothek. Bewertungen im MusicBee-Format, das auch foobar2000 und die meisten Tagger lesen. Der Tag-Editor schreibt immer in die Dateien.",
    writeBackHint2:
      "Gilt ab dem Einschalten: Was vorher nur in der Bibliothek geändert wurde, landet in der Datei, sobald du es noch einmal änderst.",
    writeLrc: "Synchronisierte Songtexte zusätzlich als .lrc-Datei speichern",
    writeLrcHint: "Liegt dann neben dem Song (gleicher Name, Endung .lrc). Der normale Text kommt immer in den Tag der Datei.",
    library: "Bibliothek",
    libraryCounts: (tracks: string, albums: string) => `${tracks} Titel · ${albums} Alben`,
    lastScan: (added: string, updated: string, removed: string, unchanged: string, seconds: string) =>
      `Letzter Scan: ${added} neu, ${updated} geändert, ${removed} entfernt, ${unchanged} unverändert in ${seconds} s`,
    lastScanFailed: (n: string) => `, ${n} nicht lesbar`,
    unreadableFiles: "Nicht lesbare Dateien",
  },
};

export type Messages = typeof de;
