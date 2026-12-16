//! Reads tags and audio properties from a file with lofty.

use lofty::config::ParseOptions;
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::mp4::{Mp4Codec, Mp4File};
use lofty::tag::{Accessor, ItemKey, Tag};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

/// File extensions the scanner picks up (lowercase).
pub const SUPPORTED_EXTENSIONS: &[&str] = &["flac", "mp3", "wav", "m4a", "mp4", "aac", "alac", "dsf", "dff"];

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SUPPORTED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Everything the scanner takes from a file's tags and stream properties.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackMeta {
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub duration_ms: u64,
    pub format: String,
    pub bitrate: Option<u32>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub bpm: Option<f64>,
    pub musical_key: Option<String>,
    pub comment: Option<String>,
    pub rg_track_gain: Option<f64>,
    pub rg_track_peak: Option<f64>,
    pub rg_album_gain: Option<f64>,
    pub rg_album_peak: Option<f64>,
    /// Star rating from the file (e.g. set in MusicBee), used for newly added tracks.
    pub rating: Option<u8>,
    /// Compilation flag (TCMP, cpil, COMPILATION) set.
    pub compilation: bool,
    /// Explicit lyrics (iTunes advisory 1/4, or `RATING=Explicit` from download tools).
    pub explicit: bool,
    /// MusicBrainz release type as stored (see `release_type::stored`).
    pub release_type: Option<String>,
}

pub fn read(path: &Path) -> Result<TrackMeta, String> {
    let (tagged, mp4_codec, flac_explicit) = open(path)?;
    let props = tagged.properties();

    let format = format_name(tagged.file_type(), mp4_codec);
    let mut meta = TrackMeta {
        duration_ms: props.duration().as_millis() as u64,
        bitrate: props.audio_bitrate().or(props.overall_bitrate()).filter(|&b| b > 0),
        sample_rate: props.sample_rate().filter(|&s| s > 0),
        bit_depth: props.bit_depth().filter(|&b| b > 0),
        format,
        ..Default::default()
    };

    if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
        fill_from_tag(&mut meta, tag);
    }
    meta.explicit |= flac_explicit;
    apply_fallbacks(&mut meta, path);
    Ok(meta)
}

/// MP4 containers can hold AAC or ALAC; lofty's generic API hides the codec, so read them directly.
/// FLAC is read directly too: lofty's generic tag leaves out `ITUNESADVISORY` there (third value).
fn open(path: &Path) -> Result<(TaggedFile, Option<Mp4Codec>, bool), String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if matches!(ext.as_str(), "m4a" | "mp4" | "alac") {
        let mut reader = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
        let mp4 = Mp4File::read_from(&mut reader, ParseOptions::new()).map_err(|e| e.to_string())?;
        let codec = mp4.properties().codec();
        return Ok((mp4.into(), codec, false));
    }
    if ext == "flac" {
        let mut reader = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
        let flac = lofty::flac::FlacFile::read_from(&mut reader, ParseOptions::new()).map_err(|e| e.to_string())?;
        let explicit = flac.vorbis_comments().is_some_and(|vc| {
            vc.items().any(|(k, v)| k.eq_ignore_ascii_case("ITUNESADVISORY") && matches!(v.trim(), "1" | "4"))
        });
        return Ok((flac.into(), None, explicit));
    }
    Ok((lofty::read_from_path(path).map_err(|e| e.to_string())?, None, false))
}

fn format_name(file_type: FileType, mp4_codec: Option<Mp4Codec>) -> String {
    match (file_type, mp4_codec) {
        (FileType::Mp4, Some(Mp4Codec::ALAC)) => "ALAC",
        (FileType::Mp4, Some(Mp4Codec::FLAC)) => "FLAC",
        (FileType::Mp4, Some(Mp4Codec::MP3)) => "MP3",
        (FileType::Mp4, _) | (FileType::Aac, _) => "AAC",
        (FileType::Flac, _) => "FLAC",
        (FileType::Mpeg, _) => "MP3",
        (FileType::Wav, _) => "WAV",
        (FileType::Dsf, _) => "DSF",
        (FileType::Dff, _) => "DFF",
        _ => "?",
    }
    .to_string()
}

fn fill_from_tag(meta: &mut TrackMeta, tag: &Tag) {
    let text = |s: Option<std::borrow::Cow<'_, str>>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let item = |key: ItemKey| tag.get_string(key).map(str::trim).filter(|s| !s.is_empty());

    meta.title = text(tag.title()).unwrap_or_default();
    meta.artist = text(tag.artist()).unwrap_or_default();
    meta.album = text(tag.album()).unwrap_or_default();
    meta.album_artist = item(ItemKey::AlbumArtist).map(str::to_string).unwrap_or_default();
    meta.genre = text(tag.genre());
    meta.comment = text(tag.comment());
    meta.track_no = tag.track().filter(|&n| n > 0);
    meta.disc_no = tag.disk().filter(|&n| n > 0);
    meta.year = tag
        .date()
        .map(|d| d.year as u32)
        .or_else(|| item(ItemKey::Year).and_then(parse_year))
        .or_else(|| item(ItemKey::RecordingDate).and_then(parse_year))
        .filter(|&y| y > 0);
    meta.bpm = item(ItemKey::Bpm)
        .or_else(|| item(ItemKey::IntegerBpm))
        .and_then(|s| s.replace(',', ".").parse::<f64>().ok())
        .filter(|&b| b > 0.0);
    meta.musical_key = item(ItemKey::InitialKey).map(str::to_string);
    meta.rg_track_gain = item(ItemKey::ReplayGainTrackGain).and_then(parse_gain);
    meta.rg_track_peak = item(ItemKey::ReplayGainTrackPeak).and_then(parse_gain);
    meta.rg_album_gain = item(ItemKey::ReplayGainAlbumGain).and_then(parse_gain);
    meta.rg_album_peak = item(ItemKey::ReplayGainAlbumPeak).and_then(parse_gain);
    meta.explicit = tag.get_strings(ItemKey::ParentalAdvisory).any(|v| matches!(v.trim(), "1" | "4"))
        || tag.get_strings(ItemKey::Popularimeter).any(|v| v.trim().eq_ignore_ascii_case("explicit"));
    meta.compilation = item(ItemKey::FlagCompilation).is_some_and(|v| v != "0");
    // Vorbis comments may hold one RELEASETYPE per value ("album", "live").
    let release: Vec<&str> = tag.get_strings(ItemKey::MusicBrainzReleaseType).map(str::trim).filter(|s| !s.is_empty()).collect();
    meta.release_type = super::release_type::stored(Some(release.join("; ").as_str()), meta.compilation);
    meta.rating = tag
        .ratings()
        .next()
        .map(|p| u8::from(p.rating()))
        .or_else(|| tag.get_strings(ItemKey::Popularimeter).find_map(plain_rating))
        .filter(|&r| (1..=5).contains(&r));
}

/// Fills empty fields so every track can be displayed and grouped.
fn apply_fallbacks(meta: &mut TrackMeta, path: &Path) {
    if meta.title.is_empty() {
        meta.title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    }
    if meta.album_artist.is_empty() {
        meta.album_artist = if meta.compilation && !meta.album.is_empty() {
            super::compilations::VARIOUS_ARTISTS.to_string()
        } else {
            meta.artist.clone()
        };
    }
}

/// A plain `RATING` field: 1–5 stars (iTunes/Apple Music) or the 0–100 scale (MusicBee in FLAC:
/// 20 = 1 star, 100 = 5 stars, half stars round up). Text such as "Clean"/"Explicit" is no rating.
fn plain_rating(s: &str) -> Option<u8> {
    match s.trim().parse::<u32>().ok()? {
        v @ 1..=5 => Some(v as u8),
        v @ 6..=100 => Some(((v + 10) / 20).clamp(1, 5) as u8),
        _ => None,
    }
}

/// Takes the first four-digit year from strings like "1999", "1999-05-01" or "05/1999".
pub fn parse_year(s: &str) -> Option<u32> {
    let bytes = s.as_bytes();
    bytes
        .windows(4)
        .enumerate()
        .find(|(i, w)| {
            w.iter().all(u8::is_ascii_digit)
                && (*i == 0 || !bytes[i - 1].is_ascii_digit())
                && bytes.get(i + 4).is_none_or(|b| !b.is_ascii_digit())
        })
        .and_then(|(i, _)| s[i..i + 4].parse().ok())
}

/// Parses ReplayGain values like "-6.50 dB", "+1,2 dB" or "0.987654".
pub fn parse_gain(s: &str) -> Option<f64> {
    let cleaned: String = s
        .trim()
        .trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace())
        .replace(',', ".");
    cleaned.trim().trim_start_matches('+').parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsf_properties() {
        use crate::playback::dsd::{DSD64, tests::{sigma_delta, write_dsf}};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tone.dsf");
        let tone = sigma_delta(1_000.0, 0.3, DSD64, 1.0);
        write_dsf(&path, &tone, &tone);
        assert!(is_supported(&path));
        let m = read(&path).unwrap();
        assert_eq!((m.format.as_str(), m.sample_rate, m.bit_depth), ("DSF", Some(DSD64), Some(1)));
        assert!((m.duration_ms as i64 - 1_000).abs() < 20, "{}", m.duration_ms);
        assert_eq!(m.title, "Tone");
    }

    #[test]
    fn plain_ratings() {
        assert_eq!(plain_rating("20"), Some(1));
        assert_eq!(plain_rating("60"), Some(3));
        assert_eq!(plain_rating("100"), Some(5));
        assert_eq!(plain_rating("50"), Some(3));
        assert_eq!(plain_rating("1"), Some(1));
        assert_eq!(plain_rating("4"), Some(4));
        assert_eq!(plain_rating("Clean"), None);
        assert_eq!(plain_rating("0"), None);
        assert_eq!(plain_rating("255"), None);
    }

    #[test]
    fn year_parsing() {
        assert_eq!(parse_year("1999"), Some(1999));
        assert_eq!(parse_year("1999-05-01"), Some(1999));
        assert_eq!(parse_year("05/2003"), Some(2003));
        assert_eq!(parse_year("12345"), None);
        assert_eq!(parse_year("unknown"), None);
    }

    #[test]
    fn gain_parsing() {
        assert_eq!(parse_gain("-6.50 dB"), Some(-6.5));
        assert_eq!(parse_gain("+1,25 dB"), Some(1.25));
        assert_eq!(parse_gain("0.987654"), Some(0.987654));
        assert_eq!(parse_gain("garbage"), None);
    }

    #[test]
    fn supported_extensions_ignore_case() {
        assert!(is_supported(Path::new("a/b/Song.FLAC")));
        assert!(is_supported(Path::new("song.m4a")));
        assert!(!is_supported(Path::new("cover.jpg")));
        assert!(!is_supported(Path::new("noext")));
    }

    #[test]
    fn fallbacks_fill_title_and_album_artist() {
        let mut meta = TrackMeta { artist: "Artist".into(), ..Default::default() };
        apply_fallbacks(&mut meta, Path::new("C:/music/01 Intro.flac"));
        assert_eq!(meta.title, "01 Intro");
        assert_eq!(meta.album_artist, "Artist");
    }

    /// Real-file check: `MUSIKPLAYER_TEST_FILE=<path> cargo test -- --ignored read_real_file --nocapture`
    #[test]
    #[ignore]
    fn read_real_file() {
        let path = std::env::var("MUSIKPLAYER_TEST_FILE").expect("set MUSIKPLAYER_TEST_FILE");
        println!("{:#?}", read(Path::new(&path)).unwrap());
    }
}
