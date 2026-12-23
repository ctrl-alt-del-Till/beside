# Musikplayer – Projektbeschreibung für Claude Code

**BeSide** (B-Side der Platte + „beside“): ein eigener Desktop-Musikplayer für Windows und macOS: so mächtig wie foobar2000 und MusicBee, aber so einfach zu bedienen wie Spotify, Tidal oder Apple Music. Im Mittelpunkt stehen eine Suche, die man sofort versteht, eine schöne Albumansicht, schnelle Playlists und Scrobbeln (ListenBrainz, Last.fm).

Antworte und kommentiere auf Deutsch. Code, Bezeichner und Commit-Messages auf Englisch.

Texte in der Oberfläche immer gendern, mit Doppelpunkt: „Künstler:in“, „Künstler:innen“, „Albumkünstler:in“. Wo es geht, neutrale Formen nehmen („Mitwirkende“).

Die Oberfläche ist zweisprachig (Deutsch/Englisch). Jeder neue Text kommt in `src/i18n/de.ts` und `src/i18n/en.ts`, nie fest in den Code. Fehler aus Rust, die Nutzer:innen sehen, als Code über `src-tauri/src/errors.rs` (`err:<code>:<detail>`), übersetzt in `errors` der Wörterbücher.

## Arbeitsweise

- Arbeite die Meilensteine unten der Reihe nach ab. Ein Meilenstein ist erst fertig, wenn seine Abnahmekriterien erfüllt sind und die App startet.
- Kleine, lauffähige Schritte. Nach jedem Schritt kurz sagen, was ich testen soll.
- Vor größeren Architekturentscheidungen, die hier nicht festgelegt sind, kurz nachfragen.
- Tests für die Logik in Rust (Bewertungsschnitt, Suche, Smart-Playlist-Regeln, Scrobble-Regel).
- Entwickelt wird unter Windows in VS Code. Alles muss auch unter macOS bauen.

## Technik (entschieden)

| Bereich | Wahl |
| --- | --- |
| App-Gerüst | Tauri 2 |
| Backend | Rust |
| Frontend | React + TypeScript + Vite |
| Dekodieren | `symphonia` (FLAC, MP3, WAV, AAC, ALAC) |
| Audioausgabe | `cpal` mit eigenem Wiedergabe-Thread |
| Tags lesen/schreiben | `lofty` |
| Datenbank | SQLite über `rusqlite` (bundled), Volltextsuche mit FTS5 |
| Ordner überwachen | `notify` |
| Lange Listen im Frontend | Virtualisierung (z. B. TanStack Virtual) |

Pflichtformate: FLAC, MP3, WAV, AAC/M4A, ALAC. Exotische Formate sind vorerst nicht nötig.

Leitlinie Tempo: Die App muss auch mit 50.000+ Tracks flüssig bleiben. Scans laufen im Hintergrund, die Oberfläche blockiert nie. Suche und Listen reagieren in unter 50 ms.

## Architektur

- **Rust-Backend** besitzt Wiedergabe, Bibliothek, Datenbank, Scrobbeln. Das Frontend spricht nur über Tauri-Commands und Events mit ihm.
- **Wiedergabe-Engine**: eigener Thread, dekodiert mit symphonia, gibt über cpal aus. Der nächste Track wird vorab dekodiert und nahtlos angehängt (Gapless). ReplayGain aus den Tags (Track- oder Albummodus, umschaltbar). Events an das Frontend: Position, Trackwechsel, Status.
- **Bibliothek**: Musikordner sind in den Einstellungen wählbar. Scan liest Tags mit lofty, schreibt in SQLite, extrahiert Cover in einen Cache (verkleinerte Vorschaubilder). Danach überwacht notify die Ordner und aktualisiert inkrementell.
- **Datenbank** (Vorschlag, darf verfeinert werden):
  - `tracks`: Pfad, Titel, Künstler, Albumkünstler, Album, Tracknummer, Disc, Jahr, Genre, Dauer, Format, Bitrate, Samplerate, Bittiefe, BPM, Tonart, Kommentar, Bewertung (0–5), Play-Count, zuletzt gespielt, hinzugefügt am, Dateigröße, Änderungsdatum
  - `albums`: abgeleitet aus Albumkünstler + Album, Cover-Referenz
  - `playlists`, `playlist_items` (mit Position), `playlist_folders`
  - `smart_playlists`: Regeln als JSON
  - `scrobble_queue`: noch nicht übertragene Scrobbles, je Dienst getrennt
  - FTS5-Index über Titel, Künstler, Album, Genre, Kommentar
- Bewertungen und Kommentare werden in der Datenbank gespeichert und optional in die Datei-Tags zurückgeschrieben (Einstellung).
- Songtexte kommen von LRCLIB (ohne Schlüssel), werden erst nach Bestätigung in den Datei-Tag geschrieben (nicht in die DB), synchronisierte optional als `.lrc` neben den Song (Einstellung, Standard aus). Für die Suche liegt eine Kopie des Tag-Texts in `track_lyrics`/`lyrics_fts` (bei jedem Scan der Datei neu, Quelle bleibt der Tag).

## Oberfläche

Logo: Platte, die seitlich aus der Hülle rutscht, „B“ auf der Hülle (`src/components/Logo.tsx` folgt der Akzentfarbe; App-Icons aus `src-tauri/icons/source/beside.svg` mit `npx tauri icon`, Android/iOS-Ordner danach löschen). Interner `identifier` bleibt `dev.musikplayer.app` (Datenordner!).

Dunkles Design, angelehnt an Spotify, Tidal und Apple Music. Akzentfarbe Bernstein `#F5A524` (umschaltbar: Pink `#FF2E88`, Türkis `#3BD6C6`), Hintergrund `#111113`, Flächen `#18181B`, Linien `#26262B`, Text `#EDEDEF`, gedämpfter Text `#A1A1AA`. Schrift Inter. Es gibt einen Design-Entwurf der Albumansicht mit Suche, an dem sich Layout und Verhalten orientieren.

Aufbau: oben Suchleiste, links Seitenleiste (Bibliothek, Playlists), Mitte Inhalt, unten Player-Leiste (Cover, Titel, Künstler, Qualität und Sterne zum Bewerten (Sterne erst ab 1100 px Fensterbreite), Zurück/Play-Pause/Weiter, Fortschritt, Lautstärke). Bewertungen gehen als Fenster-Event `beside:rated` an alle Ansichten. Klick auf den Titel springt zum laufenden Album und scrollt zum Titel (Radio: Ansicht „Radio“), Klick auf Künstler:in öffnet deren Seite; Klick aufs Cover öffnet das Infofenster. Der Play-Knopf ist eine kleine dunkle Platte mit Label in Akzentfarbe (`VinylIcon.tsx`); Glanz und Label-Markierung drehen sich mit 33⅓ U/min, bei Pause bleiben sie stehen.

### Albumansicht

**Kopf**: Cover groß, Albumtitel, Interpret, Jahr, Anzahl Titel, Gesamtdauer, Albumbewertung, Knöpfe „Abspielen“, „Zufall“ und „+ Playlist“.

**Albumbewertung**: automatisch aus den Liedbewertungen.
- Nur bewertete Tracks (Bewertung > 0) zählen in den Schnitt.
- Anzeige in halben Sternen (Schnitt auf 0,5 gerundet), daneben z. B. „4,2 · aus 6 von 10 Tracks“.
- Keine bewerteten Tracks: „Noch keine Bewertungen“.

**Trackliste** mit Spalten: Nr., Titel, Dauer, Bewertung, Genre, Kommentar, Qualität.
- Laufender Track wird hervorgehoben.
- Klick auf den Titel spielt ihn.
- **Bewertung**: 5 klickbare Sterne direkt in der Zeile. Klick setzt den Wert, Klick auf den gesetzten Stern setzt auf 0 zurück.
- **Qualität**: ein Badge statt zwei Spalten, z. B. „FLAC · 912 kbps · 44,1 kHz“ oder „MP3 · 320 kbps · 44,1 kHz“. Verlustfreie Formate farblich abgesetzt.
- **Kommentar**:
  - In der Liste einzeilig, gekürzt mit „…“ nach Spaltenbreite (nicht nach Zeichenzahl).
  - Hover mit ca. 400 ms Verzögerung zeigt ein Popover mit dem ganzen Text (scrollbar bei sehr langen Kommentaren). Auch per Tastaturfokus erreichbar.
  - Doppelklick öffnet ein mitwachsendes Textfeld. Enter speichert, Shift+Enter neue Zeile, Escape bricht ab.
  - Voller Kommentar zusätzlich im Detailbereich des ausgewählten Tracks.
- Spalten ein-/ausblendbar, in der Breite verstellbar, sortierbar.
- Mehrfachauswahl mit Strg/Cmd und Shift.

### Suche

- Ein einziges Suchfeld für alles: Künstler, Alben, Titel, Genre, Kommentare.
- Ergebnisse schon beim Tippen, gruppiert: Alben mit Cover, Künstler, Titel.
- Tippfehlertolerant: „Beatels“ findet „Beatles“. Umlaute normalisieren (ä = ae usw.).
- Filter als anklickbare Chips (Genre, Bewertung, Format, BPM-Bereich) statt einer Abfragesprache.
- Aus der aktuellen Suche samt Chips: „Als Smart-Playlist speichern“.

### Playlists

- Hinzufügen muss mit einem Handgriff gehen, für einen Song, mehrere ausgewählte Songs oder ein ganzes Album:
  - Drag & Drop auf eine Playlist in der Seitenleiste
  - Rechtsklick „Zu Playlist hinzufügen“ mit Suchfeld, zuletzt benutzte Playlists oben
  - Tastenkürzel öffnet dieselbe Schnellauswahl
  - Knopf „+ Playlist“ im Albumkopf
  - Hinweis, wenn Songs schon in der Playlist sind (trotzdem hinzufügen / überspringen)
- Viele Playlists: Ordner, angeheftete Favoriten, Suche in der Seitenleiste.
- Reihenfolge per Drag & Drop änderbar.

### Smart-Playlists (Logik wie Apple Music)

- Regel = Feld + Bedingung + Wert. Verknüpfung „alle“ oder „mindestens eine“, Gruppen verschachtelbar.
- Felder mindestens: Titel, Künstler, Album, Genre, Jahr, BPM, Tonart, Bewertung, Kommentar, Play-Count, zuletzt gespielt, hinzugefügt am, Format, Dauer.
- Bedingungen je nach Feldtyp: ist, ist nicht, enthält, enthält nicht, beginnt mit, größer/kleiner, zwischen, in den letzten X Tagen, nie.
- Begrenzung (z. B. 50 Songs oder 2 Stunden) und Sortierung (zufällig, zuletzt hinzugefügt, meistgespielt …).
- Aktualisiert sich live. Trefferzahl wird schon beim Erstellen angezeigt.
- Vorlagen, z. B. „4+ Sterne“, „Nie gespielt“, „Kommentar enthält …“, „BPM 120–128 + Genre House + nie gespielt“.
- Regeln werden in SQL übersetzt, nicht im Speicher gefiltert.

### Scrobbeln: ListenBrainz und Last.fm (fest dabei)

Entscheidung 12/2026: Last.fm verlangt seit 1.12.2026 für API-Schlüssel ein Pro-Abo des Schlüsselbesitzers. Deshalb gibt es zwei Dienste nebeneinander, jeder einzeln an- und abschaltbar:

- **ListenBrainz** (kostenlos, Standard): Anmeldung mit dem persönlichen Token von listenbrainz.org/settings.
- **Last.fm**: Anmeldung über den Desktop-Auth-Flow. API-Key und Secret kommen aus einer lokalen Konfigurationsdatei (`lastfm.json` im App-Konfigurationsordner), die nicht ins Repo gehört. Ohne Datei bleibt Last.fm aus. Keine Schlüssel anderer Apps verwenden.

- „Läuft gerade“ beim Start eines Tracks.
- Scrobble-Regel: Track länger als 30 s und gespielt bis zur Hälfte oder 4 Minuten, je nachdem was zuerst kommt.
- Offline: Scrobbles in `scrobble_queue` sammeln und später in Paketen nachsenden.
- Optional: Herz bei Last.fm mit 5 Sternen koppeln.
- Gemeinsam für beide: „Läuft gerade“, Scrobble-Regel und Offline-Warteschlange gelten für jeden angemeldeten Dienst.

## Meilensteine

1. **Gerüst**: Tauri 2 + React + TS, Layout mit Suchleiste, Seitenleiste, Inhalt, Player-Leiste und Farben wie oben. Startet unter Windows.
   Abnahme: App startet, leere Ansichten sichtbar.
2. **Bibliothek**: Ordner wählen, Scan im Hintergrund mit Fortschritt, Tags und Cover in SQLite und Cache, Ordnerüberwachung.
   Abnahme: 10.000 Tracks werden eingelesen, ohne dass die Oberfläche hängt; neue Dateien erscheinen automatisch.
3. **Wiedergabe**: Play, Pause, Seek, Lautstärke, Warteschlange, Gapless, ReplayGain, Mediatasten.
   Abnahme: alle Pflichtformate spielen, Album läuft ohne Lücken zwischen Tracks.
4. **Ansichten**: Alben-Raster mit Cover, Albumansicht wie beschrieben, Künstler, Titel, Genres, Ordner.
   Abnahme: Bewerten, Kommentar-Popover und -Bearbeitung funktionieren, Albumschnitt stimmt.
5. **Suche**: ein Feld, live, gruppiert, tippfehlertolerant, Filter-Chips.
   Abnahme: Ergebnisse unter 50 ms bei 50.000 Tracks.
6. **Playlists**: alle Wege zum Hinzufügen, Ordner, Favoriten, Sortieren.
7. **Smart-Playlists**: Regel-Editor, Vorlagen, „Als Smart-Playlist speichern“ aus der Suche.
8. **Scrobbeln**: ListenBrainz (Token) und Last.fm (Desktop-Auth, Pro-Schlüssel nötig), Now Playing, Scrobbeln, Offline-Warteschlange.
9. **Tags bearbeiten**: Grundfelder und Cover, auch mehrere Dateien gleichzeitig. Statistiken (Play-Count, zuletzt gespielt).

## Später

- DJ-Funktionen (in Arbeit): BPM und Tonart anzeigen und filtern, kompatible Tonarten nach Camelot-Rad vorschlagen, Playlists als Serato-Crates exportieren (siehe unten). Entschieden:
  - Tonart-Anzeige „3A · Bbm“ (Camelot + Tonart), umschaltbar (nur Camelot / wie im Tag). Erkennt Camelot, Open Key und Notennamen.
  - Passende Titel: Reiter „DJ“ im Detailbereich und Rechtsklick „Passende Titel“. Kompatibel = gleiche Tonart, ±1 auf dem Rad, Dur/Moll-Wechsel; BPM ±6 %, halbe/doppelte BPM zählen mit.
  - Fehlende Tonart/BPM per eigener Audioanalyse in Rust (Onset-Autokorrelation, Chromagramm + Krumhansl-Profile; 2 min aus der Mitte). Nur manuell (Einstellungen „Fehlende ermitteln“, Rechtsklick „Tonart/BPM ermitteln“), füllt nur leere Felder. Ergebnis in die DB (`analyzed_*` übersteht Rescans), in die Datei-Tags nur per Einstellung (Standard aus).
  - Tanzbarkeit (12/2026): 0–100 in `tracks.danceability`, läuft in derselben Analyse mit (jeder lokale Titel einmal, auch mit vorhandener Tonart/BPM). Lineare Kombination aus DFA der Lautheitskurve (Streich & Herrera, Log-Skala), Bass-Puls (20–200 Hz, normierte Onset-Autokorrelation beim Beat, 20.-Perzentil über 10-s-Fenster), Höhen-Puls (2–5,5 kHz) und Nähe zu 122 BPM. Gewichte per Regression an `target/dance-labels.tsv` (~20 selbst bewertete Titel ×6, ~70 nach Genre), `calibrate_danceability` (ignorierter Test). Reine DFA war zu ungenau (12/2026); Fehler typisch ±15 Punkte. Nur DB, nicht in Tags (später evtl. Kommentar o. Ä. für Serato). Spalte, Detail/DJ-Reiter, Smart-Feld. Im DJ-Reiter selbst setzbar (`danceability_manual`, Schätzung bleibt in `analyzed_dance`, „Schätzung verwenden“ setzt zurück; die Analyse überschreibt selbst gesetzte Werte nie). Fertiges Essentia-Modell als Sidecar getestet (12/2026): schlechter als die Formel, verworfen. Später evtl. eigenes Modell auf Essentia-Merkmalen, trainiert an selbst gesetzten Werten (ab ~150–300).
  - Spektrum-Analyzer (fertig): LED-Segmente in der Player-Leiste, FFT in Rust (24 Bänder, 50 Hz–16 kHz, +3 dB/Oktave), Klick wechselt Stil (LED / Balken / aus). Frames nur, solange sichtbar und es spielt.
- DSD (fertig, entschieden 12/2026, Vorbild foobar2000 + SACD-Plugin): DSF und DFF mit eigenem Leser. Ausgabe wählbar: „In PCM wandeln“ (Tiefpass/Dezimierung, DSD64 → 88,2 kHz, DSD128/256 → 176,4 kHz, +6 dB mit Übersteuerungsschutz, läuft durch die bestehende Engine) oder „DoP (natives DSD)“ nur im exklusiven Modus; bei DoP werden EQ, ReplayGain und Lautstärke automatisch umgangen. Natives DSD über ASIO nicht (SDK nicht frei). Tags liest lofty.
- Exklusiver Modus (fertig, Windows samt DoP mit FiiO Q3 getestet, macOS noch ungetestet): Windows WASAPI Exclusive (Crate `wasapi`), macOS CoreAudio über `coreaudio-rs` (Hog-Modus, physisches Format des Geräts = Trackrate mit 24/32 bit Integer, Ausgabe als cpal-Stream in I32). Gerät läuft mit der Rate des Tracks, kein System-Mixer; Ratenwechsel zwischen Tracks öffnet neu (kurze Lücke). Schalter „Lautstärke fest auf 100 % (am DAC regeln)“, im exklusiven Modus Standard an. Signalweg zeigt „Bit-perfekt“ nur ohne EQ/ReplayGain/Lautstärke/Umrechnung. Reihenfolge: DSD → Windows exklusiv + DoP → macOS.
- Navidrome als zweite Quelle (fertig bis auf Test mit echtem Server, entschieden 12/2026): nur abspielen, nichts geht zurück (keine Bewertungen, Play-Counts, Scrobbles an Navidrome; BeSide scrobbelt selbst). Anmeldung URL + Benutzername + Passwort, gespeichert nur Token + Salt (`navidrome.*` in `settings`). Abgleich über `search3` im Scan-Thread (bei jedem Start und per Knopf). Titel nur auf dem Server = Zeilen in `tracks` mit Pfad `navidrome:<Album-ID>/<Song-ID>.<Endung>`; gibt es ihn lokal (Künstler:in + Titel + Album, Länge ±2 s), bekommt der lokale Titel nur `remote_id` und spielt die Navidrome-Kopie, wenn die Datei nicht erreichbar ist (lokal bevorzugen). Kommt eine lokale Datei später dazu, übernimmt sie Bewertung, Play-Count, Verlauf und Playlist-Einträge. Streaming im Original (`format=raw`) mit Range-Requests in eine temporäre Datei. Tags/Songtexte/Discogs/Im-Ordner-zeigen gehen nur bei lokalen Titeln; bibliotheksweite Klangqualität und Tonart/BPM überspringen Navidrome-Titel. Keine iPhone-App (entschieden 12/2026).
- Darstellung (fertig 12/2026, `lib/theme.ts`, `ui.appearance` in localStorage): Akzent Bernstein/Pink/Türkis oder eigene Farbe (Text auf Akzentflächen automatisch dunkel/weiß, `--on-accent`), Hintergrund Dunkel/OLED-Schwarz (`data-bg`), Listen Bequem/Kompakt (`data-density`), Albumkopf mit Farbverlauf aus dem Cover (Standard an), Akzent folgt dem laufenden Cover (Standard aus, graue Cover behalten den Akzent). Cover-Farbe rechnet Rust aus dem kleinen Vorschaubild (`covers::color`, Befehl `cover_color`). Kein heller Modus (entschieden 12/2026).
- Veröffentlichung auf GitHub (dann Repo-URL als Kontakt in die User-Agents für MusicBrainz/ListenBrainz): Lizenz: vorerst keine (entschieden 12/2026): Repo öffentlich, Code nur einsehbar, „© 2026 ctrl-alt-del-Till. All rights reserved.“, App kostenlos, keine Pull Requests; bürgerlicher Name nirgends. Später evtl. offene Lizenz. README, Hinweisseite (Lizenzen der Abhängigkeiten, Quellen: Discogs, Wikipedia CC BY-SA, MusicBrainz, LRCLIB), GitHub Actions für Windows-/macOS-Installer, automatische Updates. Keine Spenden (Ko-fi entschieden: nein).
- Beta-Kanal (12/2026, vor 1.0): Schalter „Beta-Versionen erhalten“ unter Updates im Infofenster (`ui.updateBeta`, Standard aus), beim Einschalten deutliche Warnung (Fehler, Datenverlust, kein Weg zurück außer ältere Version + DB-Sicherung). Betas heißen `X.Y.Z-N` (MSI nimmt nach dem Bindestrich nur Zahlen), Anzeige „X.Y.Z Beta N“; Tag `vX.Y.Z-N` wird sofort als Pre-Release veröffentlicht. `beta.json` im festen Pre-Release `update-channel` zeigt auf die neuere von letzter Beta und letzter stabiler Version (`scripts/update-channel.sh`, nach Beta-Build und beim Veröffentlichen einer stabilen Version). Update-Suche in Rust (`updates.rs`), nur neuere Versionen: Wer Beta ausschaltet, bleibt auf der Beta, bis eine stabile sie überholt.
- Warteschlange und Position übersteht einen Neustart (startet pausiert).
- Playlists als M3U/M3U8 importieren und exportieren. Import ordnet erst nach Pfad zu, dann nach Künstler:in + Titel + Dauer; was fehlt, wird übersprungen und gemeldet.
- Playlists als Serato-Crates exportieren: Zielordner `_Serato_` wird jedes Mal gewählt.
- Nur eine Instanz; „Öffnen mit“ aus Explorer/Finder spielt Dateien außerhalb der Bibliothek nur ab (keine Aufnahme in die Bibliothek).
- Statistik (Ansicht „Statistik“ unter Bibliothek): Zeitraum-Chips (7 Tage, 30 Tage, dieses Jahr, gesamt, Rückblick frühere Jahre), Kacheln mit Vergleich zum Zeitraum davor, Toplisten (Künstler:innen, Alben, Titel als Playlist speicherbar), Verlauf, Heatmap Wochentag × Stunde, Genres, Bibliothekszahlen, „Wiederentdecken“. Grundlage `play_history`; Hörzeit = Summe der Längen gezählter Wiedergaben. Kein ListenBrainz-Import (vorerst).
- Duplikate (Eintrag „Duplikate“ in der Seitenleiste, nur sichtbar, wenn es welche gibt): gleiche:r Künstler:in + Titel (normalisiert, Remaster-Zusätze weg, Live/Remix/Edit bleiben eigene Versionen), Länge ±2 s; Neuaufnahmen (Revamped, Re-recorded, Redux …) sind eigene Versionen. Als Duplikat zählt nur derselbe Song im selben Album (Albumkünstler:in + Album); andere Ausgaben (Deluxe, Remaster) und andere Alben (Best-of, Sampler) nur per Schalter „Auch gleiche Songs auf verschiedenen Alben zeigen“, in eigenen Abschnitten; doppelte Alben gesondert. Vorschlag zum Behalten: verlustfrei > Bitrate > Samplerate > Bittiefe > Cover/Tags > Wiedergaben > Bewertung. **Nie automatisch löschen**: nur nach Bestätigung eines Dialogs, der die Dateien auflistet; dann Papierkorb (`trash`), vorher Bewertung, Kommentar, Play-Count, Verlauf und Playlist-Einträge auf die behaltene Version übertragen. „Kein Duplikat“ wird in `duplicate_ignores` gemerkt.
- Equalizer (fertig): 10 Bänder 31 Hz–16 kHz (±12 dB, Peaking-Biquads im Audio-Callback, wirkt sofort), Vorverstärker, „Automatisch absenken“ um die stärkste Anhebung, Vorlagen + eigene Vorlagen (localStorage), Einstellung in `settings` (`player.eq`). Knopf in der Player-Leiste.
- Mini-Player (fertig): eigenes rahmenloses Fenster `mini` (Cover, Titel, Transport, Fortschritt, Lautstärke), Hauptfenster solange ausgeblendet; „Immer im Vordergrund“ umschaltbar; Beenden aus dem Mini-Player startet beim nächsten Mal im Mini-Player. Fensterpositionen über `tauri-plugin-window-state` (ohne Sichtbarkeit).
- Für Audiophile (fertig): Ausgabegerät wählbar (Einstellungen, fällt auf Systemstandard zurück), Signalweg-Anzeige per Klick auf die Qualität in der Player-Leiste (Resampling, ReplayGain, EQ, Lautstärke; Hinweis auf geteilten Modus), Hi-Res-Badge/-Filter-Chip (verlustfrei ab 24 bit oder > 48 kHz), Smart-Felder Bittiefe/Samplerate.
- Klangqualität prüfen (fertig, nur manuell: Einstellungen „Jetzt prüfen“, Rechtsklick): DR-Wert nach DR-Meter (Track, Album = Mittel), Echtheits-Check für verlustfreie Dateien (harte Kante < 20,5 kHz = aus MP3/AAC, hohe Rate mit Kante ≤ 24,5 kHz = hochgerechnet, 24 bit mit leeren unteren 8 bit = aufgefüllt), Spektrogramm im Detailbereich. Ergebnis in `tracks.quality_*`/`dr`, wird bei geänderter Datei verworfen. Formulierung immer als Verdacht.
- ReplayGain selbst messen (fertig 12/2026, `library/loudness.rs`): EBU R128 / BS.1770-4 selbst umgesetzt (K-Filter, 400-ms-Blöcke, Gates −70 LUFS/−10 LU, True Peak 4×/2× überabgetastet), Bezug −18 LUFS. Nur von Hand (Einstellungen bei ReplayGain „Lautstärke ermitteln“, Rechtsklick Titel/Album), ganze Datei, nur lokale Titel. Ergebnis nur in die DB (`analyzed_rg_*`, bei geänderter Datei verworfen); Album = gemeinsames Gating über alle Blöcke aus den je Titel gespeicherten Histogrammen (`loudness_hist`, 0,1 LU), erst wenn alle lokalen Titel des Albums gemessen sind. Tags gehen vor, die Messung füllt nur Lücken; Schalter „Eigene Messung bevorzugen“ (`player.replay_gain_prefer_measured`). Signalweg zeigt „(gemessen)“. In die Datei-Tags schreiben: vorerst nicht.
- Datenbank-Sicherung (fertig 12/2026, `db_backup.rs`): `VACUUM INTO` nach `db-backups/` im App-Datenordner, automatisch vor jedem Schema-Update (Weg zurück zu einer älteren Version) und alle 7 Tage, je Art die letzten 2. Von Hand: „Jetzt sichern“, „Sichern unter …“ (Hinweis: enthält Zugangsdaten), „Wiederherstellen …“ (prüft Datei, lehnt neuere Schema-Version ab; Tausch als `library.db.restore` beim nächsten Start, vorherige DB wird gesichert; App startet neu). Cover-Cache wird nicht gesichert.
- Vorgemerkt: Schlaf-Timer (nach hinten geschoben).
- Ideen aus NaviBeat (entschieden 12/2026):
  - Fertig: Playlist-Schnellauswahl mit Häkchen (zeigt, wo die Titel schon sind; Häkchen setzen/entfernen + Speichern, Klick auf den Namen fügt wie bisher sofort hinzu); Suche in den Einstellungen mit Synonymen („bit perfect“ → exklusiver Modus); Überblenden 0–12 s (nie innerhalb eines Albums, nie im exklusiven Modus); Künstlerseite nach Typ (Alben, EPs, Singles, Live, Compilations aus `RELEASETYPE`/Compilation-Flag, sonst nur eindeutige Titelhinweise) plus „Erscheint auf“; Cover suchen über MusicBrainz/Cover Art Archive und, mit Discogs-Token, parallel bei Discogs (Kachel zeigt die Quelle; fällt eine Quelle aus, nur Hinweis) nur für einen Song oder ein Album (Rechtsklick), Songtexte: nur fehlende vorausgewählt.
  - Fertig (12/2026): AutoMix (Schalter in Warteschlange und Einstellungen, `player.automix`; beim letzten Titel 5 ähnliche Titel per Rust-Auswahl aus Genre, Jahren, BPM, gemeinsamen Playlists und Hörfolge; nicht 24 h zuvor Gespieltes, keine Titel unter 3 Sternen, höchstens 2 je Künstler:in und 1 je Album). Internetradio (Ansicht „Radio“, eigene Sender in `radio_stations`, Suche über radio-browser.info, Logos im Cover-Cache, Abspielen über die Engine mit `radio:<id>.<ext>`-Pfad und negativer Track-ID, ICY-Titel live, .pls/.m3u werden aufgelöst, kein HLS/HE-AAC; kein Scrobbeln, kein Play-Count; Ogg/Vorbis dafür in symphonia aktiviert).
  - Bibliotheks-Doktor (fertig 12/2026, Seitenleiste nur bei Funden): Prüfungen kaputte Umlaute (UTF-8 als Latin-1), geteilte Alben (Ordner + Album, abweichende Albumkünstler:in/Schreibweise), Compilations ohne „Various Artists“, unterschiedliche Jahre, fehlende/doppelte Tracknummern (Vorschlag nur aus eindeutigen Dateinamen, Disc aus „CD2“-Ordnern), fehlende Cover (→ Cover suchen). Prüfen liest nur die DB. Reparieren je Fund im Vergleich alt → neu, nur leere Felder vorausgewählt; „Kein Problem“ in `doctor_ignores`. Der Doktor ändert nur Tags, löscht/verschiebt/benennt nie Dateien um.
  - Sicherheitsnetz für alle Tag-Schreibvorgänge in Paketen (`library/safety.rs`; Doktor, Tags bearbeiten, Discogs, Cover, Songtexte samt `.lrc`-Dateien (neu angelegte löscht „Rückgängig“ wieder); nicht: einzelne Bewertungen/Kommentare per Write-back, Tonart/BPM-Analyse): vor dem ersten Schreiben byte-genaue Kopie der Datei nach `tag-backups/<batch>/` im App-Datenordner, danach Prüfwert über alle Audiopakete (symphonia, ohne Dekodieren) vorher/nachher, bei Abweichung oder Fehler sofort zurück aus der Sicherung. Verlauf in `tag_batches`/`tag_history`, „Rückgängig“ im Schreibverlauf (Doktor-Kopf und Einstellungen); seitdem geänderte Dateien nur nach Rückfrage. Größe in den Einstellungen (Dateien): Aus, 1, 2 (Standard), 4, 8, 10 GB, ältere zuerst weg, spätestens nach 30 Tagen; „Jetzt leeren“. Bei „Aus“ wird nur während des Schreibens kurz gesichert (Audioprüfung bleibt), kein Rückgängig; Doktor warnt dann.
  - Fertig (Runde 2, 12/2026): Übersprungen-Zähler (`skip_count`: „Weiter“, bevor der Titel als gespielt zählt; AutoMix zieht bis 3 Punkte nach Anteil Skips an Skips + Plays ab; Smart-Feld, Detail). EQ je Ausgabegerät (Schalter im EQ; `player.eq.devices` nach Gerätename, sonst `player.eq`; wechselt mit dem tatsächlich geöffneten Gerät). A–Z-Leiste (Alben nach Albumkünstler:in, Künstler:innen, Genres; ab 40 Einträgen) und Covergröße klein/normal/groß (`ui.gridSize`). Komposition und Mitwirkende aus den Tags (`composer`, `credits` als JSON [Rolle, Name]) in Detail und Infofenster, Smart-Feld Komposition. Songtext-Suche ab 2 Wörtern als Phrase (letztes Wort als Präfix), Gruppe „Songtexte“ mit passender Zeile. Wort-synchrone Songtexte (Enhanced LRC `<mm:ss.xx>`), nur wenn Tag/.lrc sie enthalten (LRCLIB liefert meist nur Zeilen).
  - Kopfhörer-Korrektur mit AutoEq (fertig 12/2026, „qualitativ das Beste“): eigene Ebene unter den 10 Bändern im EQ, parametrisch (PK/LSC/HSC als RBJ-Biquads, bis 20 Filter, `EqSettings.correction`, damit auch je Ausgabegerät). Suche über `results/INDEX.md` + empfohlene Messung aus `results/README.md` (GitHub, im App-Datenordner `autoeq/` gecacht, nach 30 Tagen neu), Profil `<Name> ParametricEQ.txt` erst bei Auswahl. Andere Messungen wählbar. Automatisch absenken = höchster Punkt der Gesamtkurve (Bänder + Korrektur); ohne Automatik gilt der Preamp des Profils. Quelle in „Über“ (AutoEq MIT; Messdaten ohne eigene Lizenz, nichts wird mitgeliefert).
  - Verschoben (entschieden 12/2026): UPnP/DLNA-Ausgabe (Plan liegt vor, erst nach neuer Freigabe).
  - Nicht gewollt: Schlummern, „Heute vor X Jahren“, Label-Ansicht, beliebte Songs, Klassik-Werke, Hörverlauf-Import (vorerst).
- Infos zu Künstler:innen (fertig): MusicBrainz (Art, Land, Daten, Genres, Mitglieder, Links), Wikipedia-Auszug über Wikidata in UI-Sprache, Discogs-Bild/-Profil nur über den MusicBrainz-Link. Cache 30 Tage in `artist_info`.
- Empfehlungen „Das könnte dich auch interessieren“ unter Album und Künstler:in (fertig; Hörfolge über `play_history`, ListenBrainz-Labs-API kann sich ändern): zwei Reihen, „In deiner Bibliothek“ (lokal per SQL berechnet: Genres/Stile, Jahre, BPM, gemeinsame Playlists, Hörfolge) und „Entdecken“ (ähnliche Künstler:innen über ListenBrainz, auch solche, die nicht in der Bibliothek sind).
- Tags von Discogs holen (fertig): Rechtsklick „Bei Discogs suchen“ → Release wählen (vorhandene `DISCOGS_RELEASE_ID` lädt direkt) → Felder per Checkbox → Vergleich alt/neu je Track → erst dann schreiben. Anmeldung mit persönlichem Discogs-Token (wie ListenBrainz).
  - Felder: Genre/Stil, Jahr, Cover; Titel, Künstler:in, Album, Tracknummern; Label, Katalognummer, Land. Release-ID wird nicht zurückgeschrieben.
  - Genre: nur **ein** Wert, der erste Discogs-Stil (Eversolo liest nur ein Genre). Weitere Stile werden an den Kommentar angehängt, getrennt mit „; “ und mit „;“ am Ende, ohne Dubletten: „DJ; Label XY; tanzbar“ → „DJ; Label XY; tanzbar; Synth-pop;“.
  - Vorhandene Werte: im Vergleich entscheiden. Leere Felder sind vorausgewählt, abweichende gefüllte nicht. Ausnahme: das Anhängen an den Kommentar ist vorausgewählt (überschreibt nichts).
