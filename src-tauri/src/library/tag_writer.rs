//! Writes tags, cover art and ratings into audio files with lofty.
//!
//! Only fields the user changed are written: `None` keeps a field, `Some("")` removes it.

use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::items::Timestamp;
use lofty::tag::items::popularimeter::{Popularimeter, StarRating};
use lofty::tag::{Accessor, ItemKey, Tag};
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TagChanges {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub year: Option<String>,
    pub track_no: Option<String>,
    pub disc_no: Option<String>,
    pub bpm: Option<String>,
    pub musical_key: Option<String>,
    pub comment: Option<String>,
    pub label: Option<String>,
    pub catalog_number: Option<String>,
    pub country: Option<String>,
}

impl TagChanges {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Changed fields as keys for the write history ("title,album"; the UI translates them),
    /// with "cover" if the cover changes too.
    pub fn summary(&self, cover: &CoverChange) -> String {
        let fields = [
            ("title", &self.title),
            ("artist", &self.artist),
            ("albumArtist", &self.album_artist),
            ("album", &self.album),
            ("genre", &self.genre),
            ("year", &self.year),
            ("trackNo", &self.track_no),
            ("discNo", &self.disc_no),
            ("bpm", &self.bpm),
            ("musicalKey", &self.musical_key),
            ("comment", &self.comment),
            ("label", &self.label),
            ("catalogNumber", &self.catalog_number),
            ("country", &self.country),
        ];
        let mut keys: Vec<&str> = fields.iter().filter(|(_, v)| v.is_some()).map(|(k, _)| *k).collect();
        if *cover != CoverChange::Keep {
            keys.push("cover");
        }
        keys.join(",")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CoverChange {
    Keep,
    Set(Vec<u8>),
    Remove,
}

/// Opens the file's main tag, creating it if the file has none yet.
fn with_tag(path: &Path, edit: impl FnOnce(&mut Tag) -> Result<(), String>) -> Result<(), String> {
    // lofty's generic tag drops plain `RATING` fields in FLAC files (MusicBee's 0–100 rating):
    // remember them and put them back after saving.
    let flac_ratings = vorbis_ratings(path)?;
    let mut file = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    if file.primary_tag().is_none() {
        let tag_type = file.primary_tag_type();
        file.insert_tag(Tag::new(tag_type));
    }
    let tag = file.primary_tag_mut().ok_or_else(|| crate::errors::err0("tags.no_writable_tag"))?;
    edit(tag)?;
    file.save_to_path(path, WriteOptions::default()).map_err(|e| e.to_string())?;
    if let Some(ratings) = flac_ratings.filter(|r| !r.is_empty()) {
        edit_vorbis(path, |vc| {
            if vc.items().any(|(k, _)| k.eq_ignore_ascii_case("RATING")) {
                return false;
            }
            for (k, v) in ratings {
                vc.push(k, v);
            }
            true
        })?;
    }
    Ok(())
}

/// Plain `RATING` fields of a FLAC file; None for other formats.
fn vorbis_ratings(path: &Path) -> Result<Option<Vec<(String, String)>>, String> {
    if lofty::file::FileType::from_path(path) != Some(lofty::file::FileType::Flac) {
        return Ok(None);
    }
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let file = lofty::flac::FlacFile::read_from(&mut f, lofty::config::ParseOptions::new()).map_err(|e| e.to_string())?;
    Ok(Some(
        file.vorbis_comments()
            .map(|vc| {
                vc.items()
                    .filter(|(k, _)| k.eq_ignore_ascii_case("RATING"))
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
    ))
}

/// Changes the Vorbis comments of a FLAC file directly; saves only if `edit` returns true.
fn edit_vorbis(path: &Path, edit: impl FnOnce(&mut lofty::ogg::tag::VorbisComments) -> bool) -> Result<(), String> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(path).map_err(|e| e.to_string())?;
    let mut file = lofty::flac::FlacFile::read_from(&mut f, lofty::config::ParseOptions::new()).map_err(|e| e.to_string())?;
    let mut vc = file.vorbis_comments().cloned().unwrap_or_default();
    if !edit(&mut vc) {
        return Ok(());
    }
    file.set_vorbis_comments(vc);
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    file.save_to(&mut f, WriteOptions::default()).map_err(|e| e.to_string())
}

/// FLAC: a plain `RATING` field on MusicBee's 0–100 scale (20 per star), as MusicBee, foobar2000
/// with its default settings and Navidrome read it. Older versions of BeSide wrote
/// `RATING:MusicBee`, which is removed.
fn write_vorbis_rating(path: &Path, stars: u8) -> Result<(), String> {
    edit_vorbis(path, |vc| {
        let items: Vec<(String, String)> = vc.take_items().collect();
        for (k, v) in items {
            let upper = k.to_ascii_uppercase();
            if upper != "RATING" && !upper.starts_with("RATING:") {
                vc.push(k, v);
            }
        }
        if stars > 0 {
            vc.push("RATING".into(), (stars as u32 * 20).to_string());
        }
        true
    })
}

fn number(field: &str, value: &str) -> Result<u32, String> {
    value.trim().parse::<u32>().map_err(|_| crate::errors::err2("tags.not_a_number", field, value))
}

pub fn write_tags(path: &Path, c: &TagChanges, cover: &CoverChange) -> Result<(), String> {
    with_tag(path, |tag| {
        fn text(tag: &mut Tag, value: &Option<String>, set: impl FnOnce(&mut Tag, String), remove: impl FnOnce(&mut Tag)) {
            match value.as_deref().map(str::trim) {
                None => {}
                Some("") => remove(tag),
                Some(v) => set(tag, v.to_string()),
            }
        }
        text(tag, &c.title, |t, v| t.set_title(v), |t| t.remove_title());
        text(tag, &c.artist, |t, v| t.set_artist(v), |t| t.remove_artist());
        text(tag, &c.album, |t, v| t.set_album(v), |t| t.remove_album());
        text(tag, &c.genre, |t, v| t.set_genre(v), |t| t.remove_genre());
        text(tag, &c.comment, |t, v| t.set_comment(v), |t| t.remove_comment());
        text(tag, &c.album_artist, |t, v| { t.insert_text(ItemKey::AlbumArtist, v); }, |t| t.remove_key(ItemKey::AlbumArtist));
        text(tag, &c.musical_key, |t, v| { t.insert_text(ItemKey::InitialKey, v); }, |t| t.remove_key(ItemKey::InitialKey));
        text(tag, &c.label, |t, v| { t.insert_text(ItemKey::Label, v); }, |t| t.remove_key(ItemKey::Label));
        text(tag, &c.catalog_number, |t, v| { t.insert_text(ItemKey::CatalogNumber, v); }, |t| t.remove_key(ItemKey::CatalogNumber));
        text(tag, &c.country, |t, v| { t.insert_text(ItemKey::ReleaseCountry, v); }, |t| t.remove_key(ItemKey::ReleaseCountry));

        match c.year.as_deref().map(str::trim) {
            None => {}
            Some("") => {
                tag.remove_date();
                tag.remove_key(ItemKey::Year);
            }
            Some(v) => {
                let year = number("year", v)?;
                tag.set_date(Timestamp { year: year as u16, ..Timestamp::default() });
            }
        }
        match c.track_no.as_deref().map(str::trim) {
            None => {}
            Some("") => tag.remove_track(),
            Some(v) => tag.set_track(number("track", v)?),
        }
        match c.disc_no.as_deref().map(str::trim) {
            None => {}
            Some("") => tag.remove_disk(),
            Some(v) => tag.set_disk(number("disc", v)?),
        }
        match c.bpm.as_deref().map(str::trim) {
            None => {}
            Some("") => {
                tag.remove_key(ItemKey::IntegerBpm);
                tag.remove_key(ItemKey::Bpm);
            }
            Some(v) => {
                let bpm: f64 = v.replace(',', ".").parse().map_err(|_| crate::errors::err2("tags.not_a_number", "bpm", v))?;
                let text = (bpm.round() as u32).to_string();
                tag.remove_key(ItemKey::Bpm);
                tag.remove_key(ItemKey::IntegerBpm);
                // ID3v2 and MP4 have an integer BPM field, Vorbis comments (FLAC) only "BPM".
                if !tag.insert_text(ItemKey::IntegerBpm, text.clone()) {
                    tag.insert_text(ItemKey::Bpm, text);
                }
            }
        }

        apply_cover(tag, cover);
        Ok(())
    })
}

/// Replaces or removes the front cover. MP4 (M4A/ALAC) stores pictures without a type: there
/// every picture counts as the cover and all of them go, otherwise the old one would stay first
/// and keep being shown (readers take the first).
pub fn apply_cover(tag: &mut Tag, cover: &CoverChange) {
    let remove_old = |tag: &mut Tag| {
        if tag.tag_type() == lofty::tag::TagType::Mp4Ilst {
            while !tag.pictures().is_empty() {
                tag.remove_picture(0);
            }
        } else {
            tag.remove_picture_type(PictureType::CoverFront);
        }
    };
    match cover {
        CoverChange::Keep => {}
        CoverChange::Remove => remove_old(tag),
        CoverChange::Set(data) => {
            remove_old(tag);
            let mime = if data.starts_with(&[0x89, b'P', b'N', b'G']) { MimeType::Png } else { MimeType::Jpeg };
            tag.push_picture(Picture::unchecked(data.clone()).pic_type(PictureType::CoverFront).mime_type(mime).build());
        }
    }
}

/// Writes a 0–5 star rating (0 removes it). Uses the MusicBee flavour of the rating frame,
/// which MusicBee, foobar2000 and most taggers understand.
pub fn write_rating(path: &Path, stars: u8) -> Result<(), String> {
    let stars = stars.min(5);
    if lofty::file::FileType::from_path(path) == Some(lofty::file::FileType::Flac) {
        return write_vorbis_rating(path, stars);
    }
    with_tag(path, |tag| {
        tag.remove_key(ItemKey::Popularimeter);
        if let Ok(rating) = StarRating::try_from(stars) {
            tag.insert_text(ItemKey::Popularimeter, Popularimeter::musicbee(rating, 0).to_string());
        }
        Ok(())
    })?;
    sync_txxx_rating(path, stars)
}

/// Some taggers (Mp3tag, djay, …) keep their own rating in an ID3v2 `TXXX:RATING` frame and show
/// that instead of the rating frame. If the file already has one, it is kept in step (same scale:
/// 1–5, or 0–100 if the old value was above 5). Files without it are left alone.
fn sync_txxx_rating(path: &Path, stars: u8) -> Result<(), String> {
    use lofty::config::ParseOptions;
    use lofty::file::FileType;
    use lofty::id3::v2::Id3v2Tag;
    use std::io::{Seek, SeekFrom};

    fn update(tag: Option<&mut Id3v2Tag>, stars: u8) -> bool {
        let Some(tag) = tag else { return false };
        let Some(old) = tag.get_user_text("RATING").map(str::to_owned) else { return false };
        if stars == 0 {
            tag.remove_user_text("RATING");
            return true;
        }
        let percent = old.trim().parse::<u32>().is_ok_and(|v| v > 5);
        let new = if percent { (stars as u32 * 20).to_string() } else { stars.to_string() };
        if new == old.trim() {
            return false;
        }
        tag.insert_user_text("RATING".into(), new);
        true
    }

    let file_type = FileType::from_path(path);
    if !matches!(file_type, Some(FileType::Mpeg | FileType::Wav)) {
        return Ok(());
    }
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(path).map_err(|e| e.to_string())?;
    let opts = ParseOptions::new();
    fn err(e: impl std::fmt::Display) -> String {
        e.to_string()
    }
    let rewind = |f: &mut std::fs::File| f.seek(SeekFrom::Start(0)).map(|_| ()).map_err(|e| e.to_string());
    match file_type {
        Some(FileType::Mpeg) => {
            let mut file = lofty::mpeg::MpegFile::read_from(&mut f, opts).map_err(err)?;
            if update(file.id3v2_mut(), stars) {
                rewind(&mut f)?;
                file.save_to(&mut f, WriteOptions::default()).map_err(err)?;
            }
        }
        _ => {
            let mut file = lofty::iff::wav::WavFile::read_from(&mut f, opts).map_err(err)?;
            if update(file.id3v2_mut(), stars) {
                rewind(&mut f)?;
                file.save_to(&mut f, WriteOptions::default()).map_err(err)?;
            }
        }
    }
    Ok(())
}

/// Writes unsynced lyrics (`None` or empty removes them): USLT in ID3v2, LYRICS in Vorbis comments, ©lyr in MP4.
pub fn write_lyrics(path: &Path, lyrics: Option<&str>) -> Result<(), String> {
    with_tag(path, |tag| {
        tag.remove_key(ItemKey::Lyrics);
        tag.remove_key(ItemKey::UnsyncLyrics);
        if let Some(text) = lyrics.map(str::trim).filter(|t| !t.is_empty()) {
            // ID3v2 only knows UnsyncLyrics (USLT), the other formats use Lyrics.
            if !tag.insert_text(ItemKey::Lyrics, text.to_string()) && !tag.insert_text(ItemKey::UnsyncLyrics, text.to_string()) {
                return Err(crate::errors::err0("tags.lyrics_unsupported"));
            }
        }
        Ok(())
    })
}

pub fn write_comment(path: &Path, comment: Option<&str>) -> Result<(), String> {
    let changes = TagChanges { comment: Some(comment.unwrap_or("").to_string()), ..Default::default() };
    write_tags(path, &changes, &CoverChange::Keep)
}

#[cfg(test)]
mod tests {
    #[test]
    fn mp4_cover_replaces_every_picture() {
        use lofty::tag::TagType;
        let pic = |b: u8| Picture::unchecked(vec![0xFF, 0xD8, 0xFF, b]).pic_type(PictureType::Other).mime_type(MimeType::Jpeg).build();
        let mut tag = Tag::new(TagType::Mp4Ilst);
        tag.push_picture(pic(1));
        tag.push_picture(pic(2));
        apply_cover(&mut tag, &CoverChange::Set(vec![0xFF, 0xD8, 0xFF, 9]));
        assert_eq!(tag.pictures().len(), 1);
        assert_eq!(tag.pictures()[0].data(), &[0xFF, 0xD8, 0xFF, 9]);
        apply_cover(&mut tag, &CoverChange::Remove);
        assert!(tag.pictures().is_empty());
        // Elsewhere only the front cover is replaced; a back cover stays.
        let mut id3 = Tag::new(TagType::Id3v2);
        id3.push_picture(Picture::unchecked(vec![1]).pic_type(PictureType::CoverBack).build());
        id3.push_picture(Picture::unchecked(vec![2]).pic_type(PictureType::CoverFront).build());
        apply_cover(&mut id3, &CoverChange::Set(vec![3]));
        assert_eq!(id3.pictures().iter().map(|p| p.data()[0]).collect::<Vec<_>>(), vec![1, 3]);
    }

    use super::*;
    use crate::library::{covers, tags};
    use std::io::Seek;

    /// Minimal PCM WAV.
    fn write_wav(path: &Path) {
        let samples = 8000usize;
        let data_len = (samples * 2) as u32;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&8000u32.to_le_bytes());
        b.extend_from_slice(&16000u32.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        b.resize(b.len() + data_len as usize, 0);
        std::fs::write(path, b).unwrap();
    }

    /// FLAC without audio frames, with these Vorbis comments.
    fn write_flac(path: &Path, comments: &[&str]) {
        let mut b = b"fLaC".to_vec();
        b.extend_from_slice(&[0x00, 0, 0, 34]); // STREAMINFO, not last
        b.extend_from_slice(&4096u16.to_be_bytes());
        b.extend_from_slice(&4096u16.to_be_bytes());
        b.extend_from_slice(&[0; 6]);
        let packed: u64 = (44_100u64 << 44) | (1 << 41) | (15 << 36) | 44_100;
        b.extend_from_slice(&packed.to_be_bytes());
        b.extend_from_slice(&[0; 16]);
        let mut vc = Vec::new();
        vc.extend_from_slice(&4u32.to_le_bytes());
        vc.extend_from_slice(b"test");
        vc.extend_from_slice(&(comments.len() as u32).to_le_bytes());
        for c in comments {
            vc.extend_from_slice(&(c.len() as u32).to_le_bytes());
            vc.extend_from_slice(c.as_bytes());
        }
        let len = vc.len() as u32;
        b.extend_from_slice(&[0x84, (len >> 16) as u8, (len >> 8) as u8, len as u8]); // VORBIS_COMMENT, last
        b.extend_from_slice(&vc);
        std::fs::write(path, b).unwrap();
    }

    fn flac_ratings(path: &Path) -> Vec<(String, String)> {
        vorbis_ratings(path).unwrap().unwrap()
    }

    #[test]
    fn musicbee_flac_rating_is_read_written_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.flac");
        write_flac(&path, &["TITLE=Song", "RATING=60"]);
        assert_eq!(tags::read(&path).unwrap().rating, Some(3));

        // Editing other fields keeps the rating.
        write_tags(&path, &TagChanges { title: set("Song 2"), ..Default::default() }, &CoverChange::Keep).unwrap();
        let m = tags::read(&path).unwrap();
        assert_eq!((m.title.as_str(), m.rating), ("Song 2", Some(3)));

        // Plain RATING on the 0–100 scale; the old RATING:MusicBee form goes.
        write_flac(&path, &["TITLE=Song", "RATING:MusicBee=40", "Rating=Clean"]);
        write_rating(&path, 4).unwrap();
        assert_eq!(flac_ratings(&path), vec![("RATING".to_string(), "80".to_string())]);
        assert_eq!(tags::read(&path).unwrap().rating, Some(4));
        write_rating(&path, 0).unwrap();
        assert!(flac_ratings(&path).is_empty());
        assert_eq!(tags::read(&path).unwrap().title, "Song");
    }

    #[test]
    fn star_scale_and_text_ratings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.flac");
        write_flac(&path, &["TITLE=Song", "Rating=4"]);
        assert_eq!(tags::read(&path).unwrap().rating, Some(4));
        write_flac(&path, &["TITLE=Song", "Rating=Clean"]);
        let m = tags::read(&path).unwrap();
        assert_eq!((m.rating, m.explicit), (None, false));
        write_flac(&path, &["TITLE=Song", "Rating=Explicit", "RATING=80"]);
        let m = tags::read(&path).unwrap();
        assert_eq!((m.rating, m.explicit), (Some(4), true));
        write_flac(&path, &["TITLE=Song", "ITUNESADVISORY=1"]);
        assert!(tags::read(&path).unwrap().explicit);
    }

    fn png() -> Vec<u8> {

        let img = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 100, 0]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn set(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    #[test]
    fn write_read_and_remove_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        write_wav(&path);
        let changes = TagChanges {
            title: set("Jóga"),
            artist: set("Björk"),
            album: set("Homogenic"),
            genre: set("Electronic"),
            year: set("1997"),
            track_no: set("3"),
            comment: set("Zeile 1\nZeile 2"),
            ..Default::default()
        };
        write_tags(&path, &changes, &CoverChange::Keep).unwrap();
        let m = tags::read(&path).unwrap();
        assert_eq!((m.title.as_str(), m.artist.as_str(), m.album.as_str()), ("Jóga", "Björk", "Homogenic"));
        assert_eq!((m.year, m.track_no, m.genre.as_deref()), (Some(1997), Some(3), Some("Electronic")));
        assert_eq!(m.comment.as_deref(), Some("Zeile 1\nZeile 2"));

        // Untouched fields stay, emptied fields go.
        write_tags(&path, &TagChanges { genre: set(""), title: set("Joga (Remix)"), ..Default::default() }, &CoverChange::Keep).unwrap();
        let m = tags::read(&path).unwrap();
        assert_eq!((m.title.as_str(), m.artist.as_str(), m.genre), ("Joga (Remix)", "Björk", None));
    }

    #[test]
    fn invalid_number_is_reported_and_nothing_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        write_wav(&path);
        let before = std::fs::read(&path).unwrap();
        let err = write_tags(&path, &TagChanges { title: set("X"), year: set("neunzehn"), ..Default::default() }, &CoverChange::Keep);
        assert!(err.unwrap_err().starts_with("err:tags.not_a_number:year"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn cover_set_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        write_wav(&path);
        write_tags(&path, &TagChanges::default(), &CoverChange::Set(png())).unwrap();
        assert!(covers::find_source(&path).is_some());
        write_tags(&path, &TagChanges::default(), &CoverChange::Remove).unwrap();
        assert!(covers::find_source(&path).is_none());
    }

    fn txxx_rating(path: &Path) -> Option<String> {
        let mut f = std::fs::File::open(path).unwrap();
        let file = lofty::iff::wav::WavFile::read_from(&mut f, lofty::config::ParseOptions::new()).unwrap();
        file.id3v2().and_then(|t| t.get_user_text("RATING").map(str::to_owned))
    }

    fn set_txxx_rating(path: &Path, value: &str) {
        let mut f = std::fs::OpenOptions::new().read(true).write(true).open(path).unwrap();
        let mut file = lofty::iff::wav::WavFile::read_from(&mut f, lofty::config::ParseOptions::new()).unwrap();
        let mut tag = file.id3v2().cloned().unwrap_or_default();
        tag.insert_user_text("RATING".into(), value.into());
        file.set_id3v2(tag);
        f.seek(std::io::SeekFrom::Start(0)).unwrap();
        file.save_to(&mut f, WriteOptions::default()).unwrap();
    }

    #[test]
    fn existing_txxx_rating_follows_the_stars() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        write_wav(&path);

        // No TXXX:RATING: none is added.
        write_rating(&path, 3).unwrap();
        assert_eq!(txxx_rating(&path), None);
        assert_eq!(tags::read(&path).unwrap().rating, Some(3));

        // 1–5 scale, as in the reported file.
        set_txxx_rating(&path, "2");
        write_rating(&path, 4).unwrap();
        assert_eq!(txxx_rating(&path).as_deref(), Some("4"));
        assert_eq!(tags::read(&path).unwrap().rating, Some(4));

        // 0–100 scale stays 0–100.
        set_txxx_rating(&path, "60");
        write_rating(&path, 5).unwrap();
        assert_eq!(txxx_rating(&path).as_deref(), Some("100"));

        // 0 stars removes it.
        write_rating(&path, 0).unwrap();
        assert_eq!(txxx_rating(&path), None);
    }

    /// Edits a COPY of a real file: `MUSIKPLAYER_TEST_FILE=<path> cargo test -- --ignored edit_real_file_copy --nocapture`
    #[test]
    #[ignore]
    fn edit_real_file_copy() {
        let src = std::env::var("MUSIKPLAYER_TEST_FILE").expect("set MUSIKPLAYER_TEST_FILE");
        let dir = tempfile::tempdir().unwrap();
        let ext = Path::new(&src).extension().unwrap().to_string_lossy().into_owned();
        let path = dir.path().join(format!("copy.{ext}"));
        std::fs::copy(&src, &path).unwrap();
        let before = tags::read(&path).unwrap();
        write_tags(&path, &TagChanges { comment: set("Testkommentar"), bpm: set("124"), ..Default::default() }, &CoverChange::Set(png())).unwrap();
        write_rating(&path, 4).unwrap();
        let after = tags::read(&path).unwrap();
        println!("before: {before:?}\nafter:  {after:?}");
        assert_eq!(after.title, before.title);
        assert_eq!(after.duration_ms, before.duration_ms);
        assert_eq!(after.comment.as_deref(), Some("Testkommentar"));
        assert_eq!(after.bpm, Some(124.0));
        assert_eq!(after.rating, Some(4));
        assert!(covers::find_source(&path).is_some());
        // The audio must still decode completely.
        let mut dec = crate::playback::decoder::TrackDecoder::open(&path).unwrap();
        let (mut buf, mut samples) = (Vec::new(), 0);
        while dec.next_chunk(&mut buf).unwrap() {
            samples += buf.len();
        }
        let frames = (samples / dec.channels) as i64;
        let expected = before.duration_ms as i64 * dec.sample_rate as i64 / 1000;
        assert!((frames - expected).abs() < dec.sample_rate as i64, "decoded {frames} frames, expected about {expected}");
    }
}
