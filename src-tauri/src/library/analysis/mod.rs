//! Fills in missing BPM and keys by analysing the audio, in the background, and estimates every
//! track's danceability.
//!
//! Only empty fields are filled; values from the tags are never replaced. Results go into the
//! database (`analyzed_bpm`/`analyzed_key` keep them across rescans) and, if the setting is on,
//! BPM and key into the files' tags. Danceability (0–100) stays in the database only.

pub mod dsp;

use crate::util::now;
use super::Library;
use super::tag_writer::{CoverChange, TagChanges, write_tags};
use crate::db;
use crate::errors::err0;
use crate::playback::decoder::TrackDecoder;
use rayon::prelude::*;
use rusqlite::{Connection, ToSql, params};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, State};

/// "1": detected BPM and keys are also written into the files.
pub const SETTING_WRITE_TAGS: &str = "analysis.write_tags";
pub const EVENT_PROGRESS: &str = "library://analysis-progress";
pub const EVENT_FINISHED: &str = "library://analysis-finished";

const NEEDS_BPM: &str = "(bpm IS NULL OR bpm <= 0)";
const NEEDS_KEY: &str = "(musical_key IS NULL OR TRIM(musical_key) = '')";
/// The whole library: Navidrome songs only on request (each would be downloaded).
const NOT_ANALYSED: &str = "analyzed_at IS NULL AND path NOT LIKE 'navidrome:%'";
/// Length of audio analysed per track, taken from the middle.
const WINDOW_MS: u64 = 120_000;

#[derive(Default)]
pub struct AnalysisState {
    running: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisProgress {
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisSummary {
    pub done: usize,
    pub total: usize,
    pub bpm_found: usize,
    pub key_found: usize,
    pub dance_found: usize,
    /// Files that could not be decoded.
    pub failed: usize,
    pub cancelled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisStatus {
    pub running: bool,
    /// Local tracks not analysed yet.
    pub missing: i64,
}

struct Candidate {
    id: i64,
    path: PathBuf,
    duration_ms: u64,
    need_bpm: bool,
    need_key: bool,
}

#[derive(Default)]
struct Found {
    bpm: Option<f64>,
    key: Option<&'static str>,
    dance: Option<u8>,
    failed: bool,
}


/// Up to two minutes from the middle of the file, mono, decimated to about 11 kHz.
pub fn load(path: &Path, duration_ms: u64) -> Result<(Vec<f32>, f64), String> {
    let mut dec = TrackDecoder::open(path)?;
    if duration_ms > WINDOW_MS + 10_000 {
        // Without a seek index some formats can't seek; then start at the beginning.
        let _ = dec.seek(duration_ms / 2 - WINDOW_MS / 2);
    }
    let factor = dsp::decimation(dec.sample_rate);
    let rate = dec.sample_rate as f64 / factor as f64;
    let want = (rate * WINDOW_MS as f64 / 1000.0) as usize;
    let mut decimator = dsp::Decimator::new(factor);
    let (mut chunk, mut mono, mut out) = (Vec::new(), Vec::new(), Vec::with_capacity(want));
    while out.len() < want {
        chunk.clear();
        if !dec.next_chunk(&mut chunk)? {
            break;
        }
        let ch = dec.channels;
        mono.clear();
        mono.extend(chunk.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32));
        decimator.push(&mono, &mut out);
    }
    out.truncate(want);
    Ok((out, rate))
}

fn analyse(c: &Candidate) -> Found {
    match load(&c.path, c.duration_ms) {
        Ok((x, rate)) => {
            let tempo = dsp::tempo(&x, rate);
            Found {
                bpm: if c.need_bpm { tempo.as_ref().map(|t| t.bpm) } else { None },
                key: if c.need_key { dsp::estimate_key(&x, rate) } else { None },
                dance: dsp::danceability(dsp::dfa(&x, rate), tempo.as_ref()),
                failed: false,
            }
        }
        Err(e) => {
            eprintln!("analysis: {e}");
            Found { failed: true, ..Default::default() }
        }
    }
}

/// Tracks to analyse: the given ones (again, even if analysed before) or all local ones not
/// analysed yet. Every track is analysed once for its danceability, even with BPM and key.
fn candidates(conn: &Connection, ids: Option<&[i64]>) -> rusqlite::Result<Vec<Candidate>> {
    let mut params: Vec<Box<dyn ToSql>> = Vec::new();
    let scope = match ids {
        Some(ids) => {
            params.extend(ids.iter().map(|id| Box::new(*id) as Box<dyn ToSql>));
            format!("id IN ({})", vec!["?"; ids.len()].join(", "))
        }
        None => NOT_ANALYSED.into(),
    };
    let sql = format!("SELECT id, path, duration_ms, {NEEDS_BPM}, {NEEDS_KEY} FROM tracks WHERE {scope} ORDER BY path");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params.iter().map(|p| p.as_ref())), |r| {
        Ok(Candidate {
            id: r.get(0)?,
            path: PathBuf::from(r.get::<_, String>(1)?),
            duration_ms: r.get::<_, i64>(2)?.max(0) as u64,
            need_bpm: r.get(3)?,
            need_key: r.get(4)?,
        })
    })?;
    rows.collect()
}

/// Stores a result: always in `analyzed_*`, in `danceability` unless set by hand, in
/// `bpm`/`musical_key` only where they are empty.
fn store(conn: &Connection, id: i64, f: &Found) -> rusqlite::Result<()> {
    conn.prepare_cached(&format!(
        "UPDATE tracks SET analyzed_at = ?2,
            analyzed_bpm = COALESCE(?3, analyzed_bpm), analyzed_key = COALESCE(?4, analyzed_key),
            analyzed_dance = COALESCE(?5, analyzed_dance),
            danceability = CASE WHEN danceability_manual = 0 THEN COALESCE(?5, danceability) ELSE danceability END,
            bpm = CASE WHEN {NEEDS_BPM} THEN COALESCE(?3, bpm) ELSE bpm END,
            musical_key = CASE WHEN {NEEDS_KEY} THEN COALESCE(?4, musical_key) ELSE musical_key END
         WHERE id = ?1"
    ))?
    .execute(params![id, now(), f.bpm, f.key, f.dance])?;
    Ok(())
}

fn missing(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row(
        &format!("SELECT COUNT(*) FROM tracks WHERE {NOT_ANALYSED}"),
        [],
        |r| r.get(0),
    )
}

fn run(db_path: &Path, ids: Option<Vec<i64>>, write_tags_on: bool, cancel: &AtomicBool, app: &AppHandle) -> Result<AnalysisSummary, String> {
    let conn = db::open(db_path).map_err(|e| e.to_string())?;
    let list = candidates(&conn, ids.as_deref()).map_err(|e| e.to_string())?;
    let total = list.len();
    let mut s = AnalysisSummary { done: 0, total, bpm_found: 0, key_found: 0, dance_found: 0, failed: 0, cancelled: false };
    let _ = app.emit(EVENT_PROGRESS, AnalysisProgress { done: 0, total });
    // Half the cores: the app (and playback) must stay smooth.
    let threads = std::thread::available_parallelism().map(|n| (n.get() / 2).max(1)).unwrap_or(1);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().map_err(|e| e.to_string())?;
    for chunk in list.chunks(threads * 2) {
        if cancel.load(Ordering::SeqCst) {
            s.cancelled = true;
            break;
        }
        let results: Vec<Found> = pool.install(|| {
            chunk
                .par_iter()
                .map(|c| {
                    let f = analyse(c);
                    if write_tags_on && (f.bpm.is_some() || f.key.is_some()) {
                        let changes = TagChanges {
                            bpm: f.bpm.map(|b| format!("{}", b.round() as u32)),
                            musical_key: f.key.map(str::to_string),
                            ..Default::default()
                        };
                        if let Err(e) = write_tags(&c.path, &changes, &CoverChange::Keep) {
                            eprintln!("analysis: could not write tags to {}: {e}", c.path.display());
                        }
                    }
                    f
                })
                .collect()
        });
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        for (c, f) in chunk.iter().zip(&results) {
            store(&tx, c.id, f).map_err(|e| e.to_string())?;
            s.bpm_found += f.bpm.is_some() as usize;
            s.key_found += f.key.is_some() as usize;
            s.dance_found += f.dance.is_some() as usize;
            s.failed += f.failed as usize;
        }
        tx.commit().map_err(|e| e.to_string())?;
        s.done += chunk.len();
        let _ = app.emit(EVENT_PROGRESS, AnalysisProgress { done: s.done, total });
    }
    Ok(s)
}

#[tauri::command]
pub fn analysis_status(lib: State<'_, Library>) -> Result<AnalysisStatus, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    Ok(AnalysisStatus { running: lib.analysis.running.load(Ordering::SeqCst), missing: missing(&conn).map_err(|e| e.to_string())? })
}

/// Starts the analysis of the given tracks, or of all tracks with missing values.
#[tauri::command]
pub fn analysis_start(track_ids: Option<Vec<i64>>, app: AppHandle, lib: State<'_, Library>) -> Result<(), String> {
    if lib.analysis.running.swap(true, Ordering::SeqCst) {
        return Err(err0("analysis.running"));
    }
    lib.analysis.cancel.store(false, Ordering::SeqCst);
    let write_tags_on = lib.setting(SETTING_WRITE_TAGS).as_deref() == Some("1");
    let db_path = lib.db_path.clone();
    let running = lib.analysis.running.clone();
    let cancel = lib.analysis.cancel.clone();
    let spawned = std::thread::Builder::new().name("analysis".into()).spawn(move || {
        let result = run(&db_path, track_ids, write_tags_on, &cancel, &app);
        running.store(false, Ordering::SeqCst);
        let _ = app.emit(EVENT_FINISHED, result);
    });
    if let Err(e) = spawned {
        lib.analysis.running.store(false, Ordering::SeqCst);
        return Err(e.to_string());
    }
    Ok(())
}

#[tauri::command]
pub fn analysis_cancel(lib: State<'_, Library>) {
    lib.analysis.cancel.store(true, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Connection {
        let conn = db::open_in_memory().unwrap();
        let rows: [(&str, Option<f64>, Option<&str>); 4] =
            [("both", Some(120.0), Some("Am")), ("no bpm", None, Some("8A")), ("no key", Some(128.0), Some(" ")), ("nothing", Some(0.0), None)];
        for (i, (title, bpm, key)) in rows.iter().enumerate() {
            conn.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, format, bpm, musical_key, added_at, file_size, file_mtime)
                 VALUES (?1, ?2, 'X', 'X', '', 'FLAC', ?3, ?4, 0, 0, 0)",
                params![format!("/m/{i}"), title, bpm, key],
            )
            .unwrap();
        }
        conn
    }

    #[test]
    fn every_track_once_and_only_empty_fields_are_filled() {
        let conn = library();
        let list = candidates(&conn, None).unwrap();
        let got: Vec<(i64, bool, bool)> = list.iter().map(|c| (c.id, c.need_bpm, c.need_key)).collect();
        assert_eq!(got, vec![(1, false, false), (2, true, false), (3, false, true), (4, true, true)]);
        assert_eq!(missing(&conn).unwrap(), 4);

        let found = Found { bpm: Some(124.0), key: Some("Dm"), dance: Some(63), failed: false };
        for c in &list {
            store(&conn, c.id, &found).unwrap();
        }
        let rows: Vec<(Option<f64>, Option<String>)> = conn
            .prepare("SELECT bpm, musical_key FROM tracks ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (Some(120.0), Some("Am".into())),
                (Some(124.0), Some("8A".into())),
                (Some(128.0), Some("Dm".into())),
                (Some(124.0), Some("Dm".into())),
            ]
        );
        let dance: Vec<Option<i64>> =
            conn.prepare("SELECT danceability FROM tracks").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(dance, vec![Some(63); 4]);
        assert_eq!(missing(&conn).unwrap(), 0);
        assert!(candidates(&conn, None).unwrap().is_empty(), "analysed tracks are not picked again");
        // Asked for explicitly, they are analysed again (danceability), filling nothing else.
        assert_eq!(candidates(&conn, Some(&[1, 2])).unwrap().iter().map(|c| (c.need_bpm, c.need_key)).collect::<Vec<_>>(), vec![(false, false); 2]);
        // A failed estimate keeps the old value.
        store(&conn, 1, &Found::default()).unwrap();
        let d: Option<i64> = conn.query_row("SELECT danceability FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(d, Some(63));
    }

    #[test]
    fn hand_set_danceability_wins_over_the_analysis() {
        use crate::library::views::{DanceChange, set_danceability};
        let conn = library();
        let found = |n| Found { dance: Some(n), ..Default::default() };
        store(&conn, 1, &found(40)).unwrap();
        assert_eq!(set_danceability(&conn, 1, Some(90)).unwrap(), DanceChange { danceability: Some(90), manual: true });
        // A new analysis only updates the estimate behind it.
        store(&conn, 1, &found(45)).unwrap();
        let (d, est): (Option<i64>, Option<i64>) =
            conn.query_row("SELECT danceability, analyzed_dance FROM tracks WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((d, est), (Some(90), Some(45)));
        // Reset: back to the estimate, and the analysis may update it again.
        assert_eq!(set_danceability(&conn, 1, None).unwrap(), DanceChange { danceability: Some(45), manual: false });
        store(&conn, 1, &found(50)).unwrap();
        let d: Option<i64> = conn.query_row("SELECT danceability FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(d, Some(50));
        // Values above 100 are capped; a track never analysed resets to empty.
        assert_eq!(set_danceability(&conn, 2, Some(150)).unwrap().danceability, Some(100));
        assert_eq!(set_danceability(&conn, 2, None).unwrap(), DanceChange { danceability: None, manual: false });
    }

    #[test]
    fn analysed_values_survive_a_rescan() {
        let conn = library();
        store(&conn, 4, &Found { bpm: Some(124.0), key: Some("Dm"), dance: Some(50), failed: false }).unwrap();
        // What the scanner does when the file changed but its tags still have no BPM/key.
        crate::library::scanner::tests::rescan_with(&conn, "/m/3", None, None);
        let (bpm, key): (Option<f64>, Option<String>) =
            conn.query_row("SELECT bpm, musical_key FROM tracks WHERE id = 4", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((bpm, key.as_deref()), (Some(124.0), Some("Dm")));
        // A value in the tags wins.
        crate::library::scanner::tests::rescan_with(&conn, "/m/3", Some(100.0), Some("C"));
        let (bpm, key): (Option<f64>, Option<String>) =
            conn.query_row("SELECT bpm, musical_key FROM tracks WHERE id = 4", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((bpm, key.as_deref()), (Some(100.0), Some("C")));
    }

    /// The whole path on a real file: WAV with a beat → decode, decimate, estimate.
    #[test]
    fn analyses_a_wav_file() {
        let rate = 44100u32;
        let beat = dsp::tests::beat(126.0, 40.0);
        // Upsample the 11025 Hz test signal by 4 (sample-and-hold is fine for this).
        let samples: Vec<i16> = beat.iter().flat_map(|v| std::iter::repeat_n((v * 20000.0) as i16, 4)).collect();
        let dir = std::env::temp_dir().join(format!("musikplayer-analysis-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("beat.wav");
        let data_len = (samples.len() * 2) as u32;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        samples.iter().for_each(|s| b.extend_from_slice(&s.to_le_bytes()));
        std::fs::write(&path, b).unwrap();

        let c = Candidate { id: 1, path: path.clone(), duration_ms: 40_000, need_bpm: true, need_key: false };
        let f = analyse(&c);
        std::fs::remove_dir_all(&dir).ok();
        assert!(!f.failed);
        let bpm = f.bpm.expect("tempo");
        assert!((bpm - 126.0).abs() <= 0.6, "got {bpm}");
        assert!(f.dance.expect("danceability") >= 60, "{:?}", f.dance);
    }

    /// Calibration on real files: `target/dance-labels.tsv` (rating 0–100, weight, duration in ms or 0,
    /// path, name). Prints the estimate next to the rating.
    /// `cargo test calibrate_danceability -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn calibrate_danceability() {
        let list = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/target/dance-labels.tsv")).unwrap();
        let rows: Vec<Vec<String>> = list.lines().map(|l| l.split('\t').map(str::to_string).collect()).collect();
        let out: Vec<String> = rows
            .par_iter()
            .map(|r| {
                let path = Path::new(&r[3]);
                let mut duration: u64 = r[2].parse().unwrap();
                if duration == 0 {
                    use lofty::file::AudioFile;
                    duration = lofty::read_from_path(path).map_or(0, |f| f.properties().duration().as_millis() as u64);
                }
                let Ok((x, rate)) = load(path, duration) else { return format!("{}\tFAIL\t{}", r[0], r[4]) };
                let t = dsp::tempo(&x, rate);
                let d = dsp::dfa(&x, rate);
                format!(
                    "{:>3}\t{:>3}\t{:.3}\t{:.2}\t{:.2}\t{:.1}\t{}",
                    dsp::danceability(d, t.as_ref()).map_or(-1, i32::from),
                    r[0],
                    d.unwrap_or(-1.0),
                    t.as_ref().map_or(0.0, |t| t.bass_pulse),
                    t.as_ref().map_or(0.0, |t| t.high_pulse),
                    t.as_ref().map_or(0.0, |t| t.bpm),
                    r[4]
                )
            })
            .collect();
        for l in out {
            println!("CAL\t{l}");
        }
    }
}
