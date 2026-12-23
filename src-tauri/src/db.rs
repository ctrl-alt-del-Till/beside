//! SQLite connection setup and schema migrations.

use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;
use std::path::Path;

/// Schema migrations. Index `i` upgrades the database from version `i` to `i + 1`.
/// Never edit an existing entry once it shipped; append a new one instead.
const MIGRATIONS: &[&str] = &[
    // v1: library basics
    r#"
    CREATE TABLE music_folders (
        path        TEXT PRIMARY KEY,
        added_at    INTEGER NOT NULL
    );

    CREATE TABLE albums (
        id          INTEGER PRIMARY KEY,
        artist      TEXT NOT NULL,
        title       TEXT NOT NULL,
        artist_key  TEXT NOT NULL,
        title_key   TEXT NOT NULL,
        year        INTEGER,
        cover_path  TEXT,
        UNIQUE (artist_key, title_key)
    );

    CREATE TABLE tracks (
        id              INTEGER PRIMARY KEY,
        path            TEXT NOT NULL UNIQUE,
        title           TEXT NOT NULL,
        artist          TEXT NOT NULL,
        album_artist    TEXT NOT NULL,
        album           TEXT NOT NULL,
        album_id        INTEGER REFERENCES albums(id),
        track_no        INTEGER,
        disc_no         INTEGER,
        year            INTEGER,
        genre           TEXT,
        duration_ms     INTEGER NOT NULL DEFAULT 0,
        format          TEXT NOT NULL,
        bitrate         INTEGER,
        sample_rate     INTEGER,
        bit_depth       INTEGER,
        bpm             REAL,
        musical_key     TEXT,
        comment         TEXT,
        rg_track_gain   REAL,
        rg_track_peak   REAL,
        rg_album_gain   REAL,
        rg_album_peak   REAL,
        rating          INTEGER NOT NULL DEFAULT 0 CHECK (rating BETWEEN 0 AND 5),
        play_count      INTEGER NOT NULL DEFAULT 0,
        last_played     INTEGER,
        added_at        INTEGER NOT NULL,
        file_size       INTEGER NOT NULL,
        file_mtime      INTEGER NOT NULL
    );

    CREATE INDEX tracks_album_id ON tracks(album_id);
    CREATE INDEX tracks_artist ON tracks(artist COLLATE NOCASE);
    CREATE INDEX tracks_genre ON tracks(genre COLLATE NOCASE);
    "#,
    // v2: key/value settings (volume, ReplayGain mode, ...)
    r#"
    CREATE TABLE settings (
        key     TEXT PRIMARY KEY,
        value   TEXT NOT NULL
    );
    "#,
    // v3: full-text search. `search_text()` is registered in `configure`.
    r#"
    CREATE VIRTUAL TABLE search_fts USING fts5(
        title, artist, album, genre, comment,
        tokenize = 'unicode61 remove_diacritics 2',
        prefix = '2 3'
    );
    CREATE VIRTUAL TABLE search_vocab USING fts5vocab(search_fts, row);

    INSERT INTO search_fts (rowid, title, artist, album, genre, comment)
    SELECT id, search_text(title),
           search_text(CASE WHEN album_artist = artist THEN artist ELSE artist || ' ' || album_artist END),
           search_text(album), search_text(COALESCE(genre, '')), search_text(COALESCE(comment, ''))
    FROM tracks;

    CREATE TRIGGER tracks_search_insert AFTER INSERT ON tracks BEGIN
        INSERT INTO search_fts (rowid, title, artist, album, genre, comment)
        VALUES (new.id, search_text(new.title),
                search_text(CASE WHEN new.album_artist = new.artist THEN new.artist ELSE new.artist || ' ' || new.album_artist END),
                search_text(new.album), search_text(COALESCE(new.genre, '')), search_text(COALESCE(new.comment, '')));
    END;
    CREATE TRIGGER tracks_search_delete AFTER DELETE ON tracks BEGIN
        DELETE FROM search_fts WHERE rowid = old.id;
    END;
    CREATE TRIGGER tracks_search_update AFTER UPDATE OF title, artist, album_artist, album, genre, comment ON tracks BEGIN
        DELETE FROM search_fts WHERE rowid = old.id;
        INSERT INTO search_fts (rowid, title, artist, album, genre, comment)
        VALUES (new.id, search_text(new.title),
                search_text(CASE WHEN new.album_artist = new.artist THEN new.artist ELSE new.artist || ' ' || new.album_artist END),
                search_text(new.album), search_text(COALESCE(new.genre, '')), search_text(COALESCE(new.comment, '')));
    END;
    "#,
    // v4: playlists. Items have their own id so a track can appear twice in a playlist.
    r#"
    CREATE TABLE playlist_folders (
        id          INTEGER PRIMARY KEY,
        name        TEXT NOT NULL,
        parent_id   INTEGER REFERENCES playlist_folders(id) ON DELETE SET NULL,
        position    INTEGER NOT NULL DEFAULT 0,
        collapsed   INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE playlists (
        id              INTEGER PRIMARY KEY,
        name            TEXT NOT NULL,
        folder_id       INTEGER REFERENCES playlist_folders(id) ON DELETE SET NULL,
        position        INTEGER NOT NULL DEFAULT 0,
        pinned          INTEGER NOT NULL DEFAULT 0,
        created_at      INTEGER NOT NULL,
        last_used_at    INTEGER
    );
    CREATE TABLE playlist_items (
        id          INTEGER PRIMARY KEY,
        playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
        track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
        position    INTEGER NOT NULL
    );
    CREATE INDEX playlist_items_order ON playlist_items(playlist_id, position);
    CREATE INDEX playlist_items_track ON playlist_items(track_id);
    "#,
    // v5: smart playlists are playlists with rules (JSON) instead of items.
    r#"
    ALTER TABLE playlists ADD COLUMN rules TEXT;
    "#,
    // v6: Last.fm scrobbles waiting to be sent (offline queue).
    r#"
    CREATE TABLE scrobble_queue (
        id              INTEGER PRIMARY KEY,
        artist          TEXT NOT NULL,
        title           TEXT NOT NULL,
        album           TEXT NOT NULL DEFAULT '',
        album_artist    TEXT NOT NULL DEFAULT '',
        duration_s      INTEGER NOT NULL DEFAULT 0,
        timestamp       INTEGER NOT NULL
    );
    "#,
    // v7: one queue per service (Last.fm, ListenBrainz).
    r#"
    ALTER TABLE scrobble_queue ADD COLUMN service TEXT NOT NULL DEFAULT 'lastfm';
    CREATE INDEX scrobble_queue_service ON scrobble_queue(service, timestamp);
    "#,
    // v8: cached artist information (MusicBrainz, Wikipedia, Discogs), per UI language.
    r#"
    CREATE TABLE artist_info (
        name_key    TEXT NOT NULL,
        lang        TEXT NOT NULL,
        json        TEXT NOT NULL,
        fetched_at  INTEGER NOT NULL,
        PRIMARY KEY (name_key, lang)
    );
    "#,
    // v9: every counted play (for "listened together" recommendations) and cached similar artists.
    r#"
    CREATE TABLE play_history (
        id          INTEGER PRIMARY KEY,
        track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
        played_at   INTEGER NOT NULL
    );
    CREATE INDEX play_history_time ON play_history(played_at);
    CREATE INDEX play_history_track ON play_history(track_id);
    CREATE TABLE similar_artists (
        mbid        TEXT PRIMARY KEY,
        json        TEXT NOT NULL,
        fetched_at  INTEGER NOT NULL
    );
    "#,
    // v10: BPM and key from the audio analysis, kept apart so rescans don't lose them.
    r#"
    ALTER TABLE tracks ADD COLUMN analyzed_at INTEGER;
    ALTER TABLE tracks ADD COLUMN analyzed_bpm REAL;
    ALTER TABLE tracks ADD COLUMN analyzed_key TEXT;
    "#,
    // v11: duplicate groups the user marked as "not a duplicate" (sorted track ids, comma-separated).
    r#"
    CREATE TABLE duplicate_ignores (
        signature   TEXT PRIMARY KEY,
        created_at  INTEGER NOT NULL
    );
    "#,
    // v12: explicit lyrics flag. Ratings in FLAC files (plain RATING) were not read before:
    // every file is read again on the next scan.
    r#"
    ALTER TABLE tracks ADD COLUMN explicit INTEGER NOT NULL DEFAULT 0;
    UPDATE tracks SET file_mtime = 0;
    "#,
    // v13: sound quality check (DR value, hard cut in the spectrum, padded bits).
    r#"
    ALTER TABLE tracks ADD COLUMN quality_at INTEGER;
    ALTER TABLE tracks ADD COLUMN dr INTEGER;
    ALTER TABLE tracks ADD COLUMN quality_cutoff INTEGER;
    ALTER TABLE tracks ADD COLUMN quality_bits INTEGER;
    ALTER TABLE tracks ADD COLUMN quality_verdict TEXT;
    "#,
    // v14: Navidrome. Songs only on the server are rows with a `navidrome:` path; a local track
    // that also exists there remembers the song id as its fallback.
    r#"
    ALTER TABLE tracks ADD COLUMN remote_id TEXT;
    "#,
    // v15: release type (MusicBrainz RELEASETYPE or the compilation flag) for the artist page.
    // Every file is read again on the next scan to fill it: a negative mtime forces that and
    // still tells the scanner the file itself is unchanged (so quality results stay).
    r#"
    ALTER TABLE tracks ADD COLUMN release_type TEXT;
    UPDATE tracks SET file_mtime = -file_mtime WHERE path NOT LIKE 'navidrome:%' AND file_mtime > 0;
    "#,
    // v16: internet radio stations (own list; search via radio-browser.info).
    r#"
    CREATE TABLE radio_stations (
        id          INTEGER PRIMARY KEY,
        name        TEXT NOT NULL,
        url         TEXT NOT NULL,
        uuid        TEXT,
        homepage    TEXT,
        country     TEXT,
        tags        TEXT,
        codec       TEXT,
        bitrate     INTEGER,
        logo        TEXT,
        position    INTEGER NOT NULL DEFAULT 0,
        added_at    INTEGER NOT NULL,
        last_played_at INTEGER
    );
    "#,
    // v17: every batch of tag changes, with a backup of each file before it was written, so a
    // batch can be undone (Library Doctor, tag editor, Discogs, covers, lyrics).
    r#"
    CREATE TABLE tag_batches (
        id          INTEGER PRIMARY KEY,
        source      TEXT NOT NULL,
        label       TEXT NOT NULL,
        created_at  INTEGER NOT NULL,
        undone_at   INTEGER,
        -- Backups deleted (age or space): no undo any more.
        pruned      INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE tag_history (
        id          INTEGER PRIMARY KEY,
        batch_id    INTEGER NOT NULL REFERENCES tag_batches(id) ON DELETE CASCADE,
        track_id    INTEGER,
        path        TEXT NOT NULL,
        backup      TEXT NOT NULL,
        size_after  INTEGER NOT NULL,
        mtime_after INTEGER NOT NULL,
        -- Short description of what changed, for the list ("Album: A → B").
        summary     TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX tag_history_batch ON tag_history(batch_id);
    "#,
    // v18: Library Doctor findings marked as "not a problem".
    r#"
    CREATE TABLE doctor_ignores (
        finding     TEXT PRIMARY KEY,
        created_at  INTEGER NOT NULL
    );
    "#,
    // v19: danceability (0–100) from the audio analysis. Every track is analysed again once to
    // get it (BPM and key that are already there stay).
    r#"
    ALTER TABLE tracks ADD COLUMN danceability INTEGER;
    UPDATE tracks SET analyzed_at = NULL;
    "#,
    // v20: danceability from DFA plus bass and high pulses (fitted on rated tracks) instead of
    // mostly DFA. Analysed again once; the old values stay until then.
    r#"
    UPDATE tracks SET analyzed_at = NULL;
    "#,
    // v21: danceability set by hand. `danceability` is the value shown; `analyzed_dance` keeps the
    // estimate, so resetting brings it back and hand-set values can later train a model.
    r#"
    ALTER TABLE tracks ADD COLUMN analyzed_dance INTEGER;
    ALTER TABLE tracks ADD COLUMN danceability_manual INTEGER NOT NULL DEFAULT 0;
    UPDATE tracks SET analyzed_dance = danceability;
    "#,
    // v22: how often a track was skipped with "Next" before it counted as played. AutoMix picks
    // often skipped tracks less.
    r#"
    ALTER TABLE tracks ADD COLUMN skip_count INTEGER NOT NULL DEFAULT 0;
    "#,
    // v23: composer and other credits from the tags (`credits`: JSON list of [role, name]), and the
    // lyrics from the tags as a search index. The file stays the source of the lyrics: the copy is
    // rebuilt with every scan of the file. Every file is read again once (negative mtime, see v15).
    r#"
    ALTER TABLE tracks ADD COLUMN composer TEXT;
    ALTER TABLE tracks ADD COLUMN credits TEXT;
    CREATE TABLE track_lyrics (
        track_id    INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
        text        TEXT NOT NULL
    );
    CREATE VIRTUAL TABLE lyrics_fts USING fts5(
        text, content = '', contentless_delete = 1,
        tokenize = 'unicode61 remove_diacritics 2'
    );
    CREATE TRIGGER track_lyrics_insert AFTER INSERT ON track_lyrics BEGIN
        INSERT INTO lyrics_fts (rowid, text) VALUES (new.track_id, search_text(new.text));
    END;
    CREATE TRIGGER track_lyrics_delete AFTER DELETE ON track_lyrics BEGIN
        DELETE FROM lyrics_fts WHERE rowid = old.track_id;
    END;
    CREATE TRIGGER track_lyrics_update AFTER UPDATE OF text ON track_lyrics BEGIN
        DELETE FROM lyrics_fts WHERE rowid = old.track_id;
        INSERT INTO lyrics_fts (rowid, text) VALUES (new.track_id, search_text(new.text));
    END;
    UPDATE tracks SET file_mtime = -file_mtime WHERE path NOT LIKE 'navidrome:%' AND file_mtime > 0;
    "#,
    // v24: ReplayGain measured by BeSide (BS.1770, see `library/loudness.rs`), used where the tags
    // have none. `loudness_hist` keeps each track's block loudness for the album value.
    r#"
    ALTER TABLE tracks ADD COLUMN loudness_at INTEGER;
    ALTER TABLE tracks ADD COLUMN loudness_hist BLOB;
    ALTER TABLE tracks ADD COLUMN analyzed_rg_track_gain REAL;
    ALTER TABLE tracks ADD COLUMN analyzed_rg_track_peak REAL;
    ALTER TABLE tracks ADD COLUMN analyzed_rg_album_gain REAL;
    ALTER TABLE tracks ADD COLUMN analyzed_rg_album_peak REAL;
    "#,
];

/// Schema version this build brings a database up to.
pub fn schema_target() -> usize {
    MIGRATIONS.len()
}

/// Opens (or creates) the database and brings the schema up to date.
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

/// Opens an in-memory database with the full schema (for tests).
#[cfg(test)]
pub fn open_in_memory() -> rusqlite::Result<Connection> {
    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> rusqlite::Result<()> {
    // WAL lets the scanner write while the UI reads.
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    // Used by the search index triggers; every connection that writes tracks needs it.
    conn.create_scalar_function(
        "search_text",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(crate::library::search::search_text(&ctx.get::<String>(0)?)),
    )?;
    // Camelot code of a key in any notation ("Bbm" → "3A"), NULL if it is not a key.
    conn.create_scalar_function(
        "camelot",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(ctx.get::<Option<String>>(0)?.and_then(|k| crate::library::camelot::code(&k))),
    )?;
    // Case- and umlaut-insensitive comparisons in smart playlist rules.
    conn.create_scalar_function(
        "fold",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(crate::library::search::fold(&ctx.get::<Option<String>>(0)?.unwrap_or_default())),
    )?;
    Ok(())
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_and_are_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        drop(open(&path).unwrap());
        let conn = open(&path).unwrap();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version as usize, MIGRATIONS.len());
    }
}
