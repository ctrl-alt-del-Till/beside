//! Offline scrobble queue (`scrobble_queue`), one set of entries per service, sent in batches.

use super::{Scrobble, TrackInfo};
use rusqlite::{Connection, params};

pub const BATCH: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    LastFm,
    ListenBrainz,
}

impl Service {
    pub fn key(self) -> &'static str {
        match self {
            Service::LastFm => "lastfm",
            Service::ListenBrainz => "listenbrainz",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SubmitError {
    /// Offline, rate limit, service down: keep the entries and retry later.
    Temporary(String),
    /// Credentials no longer valid: keep the entries, the user must sign in again.
    SignedOut(String),
    /// Refused for good (bad data): drop the entries so the queue cannot get stuck.
    Rejected(String),
}

impl SubmitError {
    pub fn message(self) -> String {
        match self {
            SubmitError::Temporary(m) | SubmitError::SignedOut(m) | SubmitError::Rejected(m) => m,
        }
    }
}

/// Somewhere scrobbles can be sent to.
pub trait Sink {
    fn submit(&self, batch: &[Scrobble]) -> Result<(), SubmitError>;
}

pub fn enqueue(conn: &Connection, service: Service, t: &TrackInfo, timestamp: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO scrobble_queue (service, artist, title, album, album_artist, duration_s, timestamp) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![service.key(), t.artist, t.title, t.album, t.album_artist, t.duration_s as i64, timestamp],
    )?;
    Ok(())
}

pub fn pending(conn: &Connection, service: Service) -> rusqlite::Result<usize> {
    conn.query_row("SELECT COUNT(*) FROM scrobble_queue WHERE service = ?1", [service.key()], |r| r.get::<_, i64>(0)).map(|n| n as usize)
}

/// Oldest first.
pub fn next_batch(conn: &Connection, service: Service) -> rusqlite::Result<Vec<Scrobble>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT id, artist, title, album, album_artist, duration_s, timestamp FROM scrobble_queue
         WHERE service = ?1 ORDER BY timestamp, id LIMIT {BATCH}"
    ))?;
    let rows = stmt.query_map([service.key()], |r| {
        Ok(Scrobble {
            id: r.get(0)?,
            track: TrackInfo {
                artist: r.get(1)?,
                title: r.get(2)?,
                album: r.get(3)?,
                album_artist: r.get(4)?,
                duration_s: r.get::<_, i64>(5)?.max(0) as u64,
            },
            timestamp: r.get(6)?,
        })
    })?;
    rows.collect()
}

fn delete(conn: &Connection, batch: &[Scrobble]) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    for s in batch {
        tx.execute("DELETE FROM scrobble_queue WHERE id = ?1", [s.id])?;
    }
    tx.commit()
}

#[derive(Debug, PartialEq)]
pub enum FlushOutcome {
    Done { sent: usize },
    RetryLater { sent: usize, error: String },
    SignedOut { error: String },
}

/// Sends the service's whole queue in batches.
pub fn flush(conn: &Connection, service: Service, sink: &dyn Sink) -> rusqlite::Result<FlushOutcome> {
    let mut sent = 0;
    loop {
        let batch = next_batch(conn, service)?;
        if batch.is_empty() {
            return Ok(FlushOutcome::Done { sent });
        }
        match sink.submit(&batch) {
            Ok(()) => {
                delete(conn, &batch)?;
                sent += batch.len();
            }
            Err(SubmitError::SignedOut(error)) => return Ok(FlushOutcome::SignedOut { error }),
            Err(SubmitError::Temporary(error)) => return Ok(FlushOutcome::RetryLater { sent, error }),
            Err(SubmitError::Rejected(error)) => {
                eprintln!("dropping {} {} scrobbles: {error}", batch.len(), service.key());
                delete(conn, &batch)?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use std::cell::RefCell;

    /// Answers with prepared results and records batch sizes.
    struct Fake {
        results: RefCell<Vec<Result<(), SubmitError>>>,
        sizes: RefCell<Vec<usize>>,
    }

    impl Fake {
        fn new(results: Vec<Result<(), SubmitError>>) -> Self {
            Self { results: RefCell::new(results), sizes: RefCell::new(Vec::new()) }
        }
    }

    impl Sink for Fake {
        fn submit(&self, batch: &[Scrobble]) -> Result<(), SubmitError> {
            self.sizes.borrow_mut().push(batch.len());
            self.results.borrow_mut().remove(0)
        }
    }

    fn fill(conn: &Connection, service: Service, n: usize) {
        for i in 0..n {
            let t = TrackInfo { artist: "A".into(), title: format!("T{i}"), album: String::new(), album_artist: String::new(), duration_s: 200 };
            enqueue(conn, service, &t, 1000 + i as i64).unwrap();
        }
    }

    #[test]
    fn sends_in_batches_of_50() {
        let conn = db::open_in_memory().unwrap();
        fill(&conn, Service::LastFm, 120);
        let sink = Fake::new(vec![Ok(()), Ok(()), Ok(())]);
        assert_eq!(flush(&conn, Service::LastFm, &sink).unwrap(), FlushOutcome::Done { sent: 120 });
        assert_eq!(*sink.sizes.borrow(), vec![50, 50, 20]);
        assert_eq!(pending(&conn, Service::LastFm).unwrap(), 0);
    }

    #[test]
    fn offline_keeps_the_queue() {
        let conn = db::open_in_memory().unwrap();
        fill(&conn, Service::LastFm, 60);
        let sink = Fake::new(vec![Ok(()), Err(SubmitError::Temporary("offline".into()))]);
        assert!(matches!(flush(&conn, Service::LastFm, &sink).unwrap(), FlushOutcome::RetryLater { sent: 50, .. }));
        assert_eq!(pending(&conn, Service::LastFm).unwrap(), 10);
    }

    #[test]
    fn signed_out_keeps_and_rejected_drops() {
        let conn = db::open_in_memory().unwrap();
        fill(&conn, Service::LastFm, 3);
        let sink = Fake::new(vec![Err(SubmitError::SignedOut("bad session".into()))]);
        assert!(matches!(flush(&conn, Service::LastFm, &sink).unwrap(), FlushOutcome::SignedOut { .. }));
        assert_eq!(pending(&conn, Service::LastFm).unwrap(), 3);
        let sink = Fake::new(vec![Err(SubmitError::Rejected("bad data".into()))]);
        assert_eq!(flush(&conn, Service::LastFm, &sink).unwrap(), FlushOutcome::Done { sent: 0 });
        assert_eq!(pending(&conn, Service::LastFm).unwrap(), 0);
    }

    #[test]
    fn services_have_separate_queues() {
        let conn = db::open_in_memory().unwrap();
        fill(&conn, Service::LastFm, 2);
        fill(&conn, Service::ListenBrainz, 5);
        let sink = Fake::new(vec![Ok(())]);
        assert_eq!(flush(&conn, Service::ListenBrainz, &sink).unwrap(), FlushOutcome::Done { sent: 5 });
        assert_eq!(pending(&conn, Service::LastFm).unwrap(), 2);
        assert_eq!(pending(&conn, Service::ListenBrainz).unwrap(), 0);
    }

    #[test]
    fn oldest_first() {
        let conn = db::open_in_memory().unwrap();
        let t = TrackInfo { artist: "A".into(), title: "new".into(), album: String::new(), album_artist: String::new(), duration_s: 1 };
        enqueue(&conn, Service::LastFm, &t, 500).unwrap();
        enqueue(&conn, Service::LastFm, &TrackInfo { title: "old".into(), ..t }, 100).unwrap();
        assert_eq!(next_batch(&conn, Service::LastFm).unwrap()[0].track.title, "old");
    }

    #[test]
    fn lastfm_errors_map_to_queue_classes() {
        use super::super::lastfm::{Api, ApiError, Credentials, LastFmSink, Transport};
        struct T(&'static str);
        impl Transport for T {
            fn post(&self, _: &[(String, String)]) -> Result<String, ApiError> {
                Ok(self.0.into())
            }
        }
        let creds = || Credentials { api_key: "k".into(), api_secret: "s".into() };
        let batch = [Scrobble { id: 1, track: TrackInfo { artist: "A".into(), title: "B".into(), album: String::new(), album_artist: String::new(), duration_s: 0 }, timestamp: 1 }];
        let check = |body: &'static str| {
            let api = Api::new(creds(), T(body));
            LastFmSink { api: &api, session_key: "sk" }.submit(&batch)
        };
        assert_eq!(check(r#"{"scrobbles":{}}"#), Ok(()));
        assert!(matches!(check(r#"{"error":9,"message":"x"}"#), Err(SubmitError::SignedOut(_))));
        assert!(matches!(check(r#"{"error":11,"message":"x"}"#), Err(SubmitError::Temporary(_))));
        assert!(matches!(check(r#"{"error":6,"message":"x"}"#), Err(SubmitError::Rejected(_))));
    }
}
