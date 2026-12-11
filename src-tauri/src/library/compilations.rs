//! Compilations: albums whose tracks have different artists.
//!
//! Without an album artist tag every track falls back to its own artist, so a compilation
//! would fall apart into one album per artist. After each scan, tracks in the same folder
//! with the same album title but different album artists are joined into one album:
//! under their common main artist ("A" and "A feat. B" → "A"), otherwise under "Various Artists".

use super::duplicates;
use super::scanner::{AlbumCache, album_artist_key, album_key};
use rusqlite::{Connection, params};
use std::collections::HashMap;

/// Album artist of compilations, the value most taggers write.
pub const VARIOUS_ARTISTS: &str = "Various Artists";

/// Album artist spellings that mean "Various Artists".
const VARIOUS_ALIASES: &[&str] = &[
    "various artists",
    "various",
    "va",
    "v.a.",
    "v. a.",
    "v/a",
    "verschiedene",
    "verschiedene interpreten",
    "verschiedene künstler",
    "diverse",
    "diverse interpreten",
];

pub fn is_various(album_artist: &str) -> bool {
    let a = album_key(album_artist);
    VARIOUS_ALIASES.contains(&a.as_str())
}

/// Folder that holds an album; "CD1", "Disc 2" etc. count as their parent folder.
fn album_folder(path: &str) -> String {
    // Paths from Windows and macOS: split at both separators.
    let dir = match path.rfind(['\\', '/']) {
        Some(i) => &path[..i],
        None => "",
    };
    let (parent, last) = match dir.rfind(['\\', '/']) {
        Some(i) => (&dir[..i], &dir[i + 1..]),
        None => ("", dir),
    };
    let folder = if is_disc_folder(last) && !parent.is_empty() { parent } else { dir };
    folder.to_lowercase()
}

fn is_disc_folder(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    ["cd", "disc", "disk"].iter().any(|p| {
        n.strip_prefix(p)
            .map(|rest| rest.trim_start_matches([' ', '_', '-', '.']))
            .is_some_and(|num| !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()))
    })
}

/// The album artist a group of tracks should share, or None if they already agree.
fn target_album_artist(album_artists: &[&str]) -> Option<String> {
    let first = album_artists.first()?;
    if album_artists.iter().any(|a| is_various(a)) {
        let all_exact = album_artists.iter().all(|a| *a == VARIOUS_ARTISTS);
        return (!all_exact).then(|| VARIOUS_ARTISTS.to_string());
    }
    let key = album_artist_key(first);
    if album_artists.iter().all(|a| album_artist_key(a) == key) {
        return None;
    }
    let main = duplicates::artist_key(first);
    if !main.is_empty() && album_artists.iter().all(|a| duplicates::artist_key(a) == main) {
        // "A" and "A feat. B": the shortest spelling is the main artist alone.
        let shortest = album_artists.iter().min_by_key(|a| a.chars().count())?;
        return Some(shortest.to_string());
    }
    Some(VARIOUS_ARTISTS.to_string())
}

/// Joins albums that fell apart by album artist (see module docs). Returns the tracks changed.
pub(crate) fn join_split_albums(tx: &Connection, albums: &mut AlbumCache) -> rusqlite::Result<usize> {
    struct Row {
        id: i64,
        album_artist: String,
        album: String,
        year: Option<u32>,
    }
    let mut groups: HashMap<(String, String), Vec<Row>> = HashMap::new();
    {
        let mut stmt = tx.prepare("SELECT id, path, album_artist, album, year FROM tracks WHERE album <> ''")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(1)?, Row { id: r.get(0)?, album_artist: r.get(2)?, album: r.get(3)?, year: r.get(4)? }))
        })?;
        for row in rows {
            let (path, row) = row?;
            groups.entry((album_folder(&path), album_key(&row.album))).or_default().push(row);
        }
    }

    let mut changed = 0;
    let mut update = tx.prepare_cached("UPDATE tracks SET album_artist = ?2, album_id = ?3 WHERE id = ?1")?;
    for rows in groups.values() {
        let names: Vec<&str> = rows.iter().map(|r| r.album_artist.as_str()).collect();
        let Some(target) = target_album_artist(&names) else { continue };
        let year = rows.iter().filter_map(|r| r.year).min();
        for row in rows.iter().filter(|r| r.album_artist != target) {
            let album_id = albums.id_for(tx, &target, &row.album, year)?;
            update.execute(params![row.id, target, album_id])?;
            changed += 1;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn various_aliases() {
        assert!(is_various("VA"));
        assert!(is_various(" Various Artists "));
        assert!(is_various("V.A."));
        assert!(is_various("Verschiedene Interpreten"));
        assert!(!is_various("Vangelis"));
    }

    #[test]
    fn disc_folders_count_as_their_parent() {
        assert_eq!(album_folder(r"D:\Musik\Comp\CD1\01.flac"), r"d:\musik\comp");
        assert_eq!(album_folder("/m/Comp/Disc 2/01.flac"), "/m/comp");
        assert_eq!(album_folder(r"D:\Musik\Comp\01.flac"), r"d:\musik\comp");
        assert_eq!(album_folder(r"D:\Musik\CDs\01.flac"), r"d:\musik\cds");
    }

    #[test]
    fn targets() {
        assert_eq!(target_album_artist(&["Jacintha", "Skye", "Roy Gaines"]), Some(VARIOUS_ARTISTS.into()));
        assert_eq!(target_album_artist(&["Moderat", "MODERAT "]), None);
        assert_eq!(target_album_artist(&["Moderat feat. X", "Moderat"]), Some("Moderat".into()));
        assert_eq!(target_album_artist(&["Various Artists", "Selofan"]), Some(VARIOUS_ARTISTS.into()));
        assert_eq!(target_album_artist(&["VA", "VA"]), Some(VARIOUS_ARTISTS.into()));
        assert_eq!(target_album_artist(&["Various Artists", "Various Artists"]), None);
    }

    fn insert(conn: &Connection, path: &str, artist: &str, album_artist: &str, album: &str) {
        let mut cache = AlbumCache::default();
        let album_id = cache.id_for(conn, album_artist, album, None).unwrap();
        conn.execute(
            "INSERT INTO tracks (path, title, artist, album_artist, album, album_id, format, added_at, file_size, file_mtime)
             VALUES (?1, 't', ?2, ?3, ?4, ?5, 'FLAC', 0, 0, 0)",
            params![path, artist, album_artist, album, album_id],
        )
        .unwrap();
    }

    fn album_of(conn: &Connection, path: &str) -> (String, i64) {
        conn.query_row("SELECT album_artist, album_id FROM tracks WHERE path = ?1", [path], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    }

    #[test]
    fn joins_compilation_in_one_folder_only() {
        let mut conn = db::open_in_memory().unwrap();
        let tx = conn.transaction().unwrap();
        insert(&tx, r"D:\M\Comp\1.flac", "Jacintha", "Jacintha", "Best Of");
        insert(&tx, r"D:\M\Comp\2.flac", "Skye", "Skye", "Best Of");
        insert(&tx, r"D:\M\Comp\CD2\3.flac", "Roy Gaines", "Roy Gaines", "Best Of");
        // Same title elsewhere: a different album, stays as it is.
        insert(&tx, r"D:\M\Other\1.flac", "Moderat", "Moderat", "Best Of");
        insert(&tx, r"D:\M\Other\2.flac", "Moderat feat. X", "Moderat feat. X", "Best Of");

        let changed = join_split_albums(&tx, &mut AlbumCache::default()).unwrap();
        assert_eq!(changed, 4);
        let (a1, id1) = album_of(&tx, r"D:\M\Comp\1.flac");
        let (_, id2) = album_of(&tx, r"D:\M\Comp\2.flac");
        let (_, id3) = album_of(&tx, r"D:\M\Comp\CD2\3.flac");
        assert_eq!(a1, VARIOUS_ARTISTS);
        assert_eq!((id1, id1), (id2, id3));
        let (o1, oid1) = album_of(&tx, r"D:\M\Other\1.flac");
        let (o2, oid2) = album_of(&tx, r"D:\M\Other\2.flac");
        assert_eq!((o1.as_str(), o2.as_str()), ("Moderat", "Moderat"));
        assert_eq!(oid1, oid2);
        assert_ne!(oid1, id1);

        // Running again changes nothing.
        assert_eq!(join_split_albums(&tx, &mut AlbumCache::default()).unwrap(), 0);
    }
}
