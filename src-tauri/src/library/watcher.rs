//! Watches the music folders and reports changed directories after a quiet period.

use super::tags;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Wait this long without new events before reporting (copying an album fires many events).
const QUIET_PERIOD: Duration = Duration::from_millis(1500);
/// Report at the latest after this long, even during a long copy.
const MAX_DELAY: Duration = Duration::from_secs(10);

/// Keeps the OS watch alive; dropping it stops watching and ends the debounce thread.
pub struct FolderWatcher {
    _watcher: RecommendedWatcher,
}

/// Starts watching `folders`. `on_change` receives the directories that need a rescan.
/// Folders that cannot be watched (e.g. offline drive) are skipped.
pub fn start(
    folders: &[PathBuf],
    on_change: impl Fn(Vec<PathBuf>) + Send + 'static,
) -> notify::Result<FolderWatcher> {
    let (tx, rx) = mpsc::channel::<Vec<PathBuf>>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| match res {
        Ok(event) if !event.kind.is_access() => {
            let _ = tx.send(event.paths);
        }
        Ok(_) => {}
        Err(err) => eprintln!("folder watcher error: {err}"),
    })?;
    for folder in folders {
        if let Err(err) = watcher.watch(folder, RecursiveMode::Recursive) {
            eprintln!("cannot watch {}: {err}", folder.display());
        }
    }

    std::thread::Builder::new()
        .name("library-watch".into())
        .spawn(move || {
            // `recv` fails once the watcher (and with it the sender) is dropped.
            while let Ok(first) = rx.recv() {
                let started = Instant::now();
                let mut paths: HashSet<PathBuf> = first.into_iter().collect();
                while started.elapsed() < MAX_DELAY {
                    match rx.recv_timeout(QUIET_PERIOD) {
                        Ok(more) => paths.extend(more),
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
                let dirs = affected_dirs(paths.into_iter().filter(|p| is_relevant(p)));
                if !dirs.is_empty() {
                    on_change(dirs);
                }
            }
        })
        .expect("failed to spawn watch thread");

    Ok(FolderWatcher { _watcher: watcher })
}

/// Audio files and directories matter; changes to images, playlists etc. are ignored.
/// A deleted path no longer exists, so a missing path without extension counts as a directory.
fn is_relevant(path: &Path) -> bool {
    tags::is_supported(path) || path.is_dir() || (!path.exists() && path.extension().is_none())
}

/// Maps changed paths to the smallest set of directories to rescan:
/// a directory stands for itself, a file for its parent. Nested directories collapse into the outer one.
pub fn affected_dirs(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    collapse_nested(
        paths
            .into_iter()
            .filter_map(|p| if p.is_dir() { Some(p) } else { p.parent().map(Path::to_path_buf) })
            .collect(),
    )
}

/// Drops directories that lie inside another one of the list.
pub fn collapse_nested(mut dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    // Parents sort before their children.
    dirs.sort();
    dirs.dedup();
    let mut result: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        if !result.iter().any(|kept| dir.starts_with(kept)) {
            result.push(dir);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn files_map_to_parents_and_nested_dirs_collapse() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let album = root.join("artist").join("album");
        fs::create_dir_all(&album).unwrap();
        fs::create_dir(root.join("other")).unwrap();

        let dirs = affected_dirs([
            album.join("01.flac"),
            album.join("02.flac"),
            root.join("artist"),
            root.join("other").join("deleted.mp3"),
        ]);
        assert_eq!(dirs, vec![root.join("artist"), root.join("other")]);
    }

    #[test]
    fn relevance_filter() {
        let dir = tempfile::tempdir().unwrap();
        assert!(is_relevant(&dir.path().join("song.flac")));
        assert!(is_relevant(dir.path()));
        assert!(is_relevant(&dir.path().join("deleted-folder")));
        assert!(!is_relevant(&dir.path().join("cover.jpg")));
    }

    #[test]
    fn reports_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (tx, rx) = mpsc::channel();
        let _w = start(std::slice::from_ref(&root), move |dirs| {
            let _ = tx.send(dirs);
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        fs::write(root.join("new.flac"), b"x").unwrap();
        let dirs = rx.recv_timeout(Duration::from_secs(10)).expect("no change reported");
        assert_eq!(dirs.len(), 1);
        assert!(dirs[0].ends_with(root.file_name().unwrap()));
    }
}
