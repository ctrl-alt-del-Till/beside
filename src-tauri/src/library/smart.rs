//! Smart playlists: rules (field + condition + value, nested "all"/"any" groups), a limit and a
//! sort order, translated into one SQL query. Nothing is filtered in memory.

use super::search::tokens;
use super::views::{TRACK_COLUMNS, TrackRow, track_from_row};
use rusqlite::types::{ToSql, Value};
use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    /// Any text field, using the search index (same umlaut handling as the search).
    Search,
    Title,
    Artist,
    Album,
    Genre,
    Comment,
    Composer,
    Key,
    Format,
    Year,
    Bpm,
    /// 0–100 from the audio analysis.
    Danceability,
    Rating,
    PlayCount,
    /// Times skipped with "Next" before the play counted.
    SkipCount,
    /// Minutes.
    Duration,
    BitDepth,
    /// kHz.
    SampleRate,
    LastPlayed,
    AddedAt,
}

enum Kind {
    Text,
    Number,
    Date,
}

impl Field {
    fn kind(self) -> Kind {
        use Field::*;
        match self {
            Search | Title | Artist | Album | Genre | Comment | Composer | Key | Format => Kind::Text,
            Year | Bpm | Danceability | Rating | PlayCount | SkipCount | Duration | BitDepth | SampleRate => Kind::Number,
            LastPlayed | AddedAt => Kind::Date,
        }
    }

    fn column(self) -> &'static str {
        use Field::*;
        match self {
            Search => "",
            Title => "t.title",
            Artist => "t.artist",
            Album => "t.album",
            Genre => "t.genre",
            Comment => "t.comment",
            Composer => "t.composer",
            Key => "t.musical_key",
            Format => "t.format",
            Year => "t.year",
            Bpm => "t.bpm",
            Danceability => "t.danceability",
            Rating => "t.rating",
            PlayCount => "t.play_count",
            SkipCount => "t.skip_count",
            Duration => "(t.duration_ms / 60000.0)",
            BitDepth => "t.bit_depth",
            SampleRate => "(t.sample_rate / 1000.0)",
            LastPlayed => "t.last_played",
            AddedAt => "t.added_at",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Op {
    Is,
    IsNot,
    Contains,
    NotContains,
    StartsWith,
    Greater,
    Less,
    Between,
    InLastDays,
    NotInLastDays,
    Never,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub field: Field,
    pub op: Op,
    #[serde(default)]
    pub value: String,
    /// Upper bound for `between`.
    #[serde(default)]
    pub value2: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Match {
    #[default]
    All,
    Any,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Node {
    Rule(Rule),
    Group(Group),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    #[serde(rename = "match")]
    pub match_: Match,
    pub rules: Vec<Node>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LimitUnit {
    Songs,
    Minutes,
    Hours,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub value: f64,
    pub unit: LimitUnit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Sort {
    #[default]
    Artist,
    Title,
    Album,
    Random,
    AddedDesc,
    PlaysDesc,
    RatingDesc,
    LastPlayedDesc,
    YearDesc,
    BpmAsc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SmartRules {
    pub root: Group,
    #[serde(default)]
    pub limit: Option<Limit>,
    #[serde(default)]
    pub sort: Sort,
    /// Keeps "random" order stable until the user shuffles again.
    #[serde(default)]
    pub seed: i64,
}

/// SQL condition (on `t` = tracks) plus its parameters.
pub struct Condition {
    pub sql: String,
    pub params: Vec<Value>,
}

pub fn condition(rules: &SmartRules, now: i64) -> Condition {
    let mut params = Vec::new();
    let sql = group_sql(&rules.root, now, &mut params);
    Condition { sql, params }
}

fn group_sql(g: &Group, now: i64, params: &mut Vec<Value>) -> String {
    let parts: Vec<String> = g.rules.iter().filter_map(|n| match n {
        Node::Rule(r) => rule_sql(r, now, params),
        Node::Group(sub) if sub.rules.is_empty() => None,
        Node::Group(sub) => Some(group_sql(sub, now, params)),
    }).collect();
    if parts.is_empty() {
        return "1".into();
    }
    let joiner = if g.match_ == Match::All { " AND " } else { " OR " };
    format!("({})", parts.join(joiner))
}

fn num(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse().ok()
}

/// `None` if the rule is incomplete (e.g. empty number); incomplete rules are ignored.
fn rule_sql(r: &Rule, now: i64, params: &mut Vec<Value>) -> Option<String> {
    let col = r.field.column();
    match (r.field.kind(), r.op) {
        (Kind::Text, _) if r.field == Field::Search => {
            let words = tokens(&r.value);
            if words.is_empty() {
                return None;
            }
            let expr = words.iter().map(|w| format!("\"{w}\"*")).collect::<Vec<_>>().join(" AND ");
            params.push(Value::Text(expr));
            let inner = "t.id IN (SELECT rowid FROM search_fts WHERE search_fts MATCH ?)";
            Some(match r.op {
                Op::IsNot | Op::NotContains => format!("NOT {inner}"),
                _ => inner.to_string(),
            })
        }
        (Kind::Text, op @ (Op::Is | Op::IsNot)) if r.field == Field::Key && super::camelot::code(&r.value).is_some() => {
            // "8A", "Am" and "A minor" are the same key.
            params.push(Value::Text(r.value.trim().to_string()));
            Some(match op {
                Op::Is => format!("camelot({col}) = camelot(?)"),
                _ => format!("COALESCE(camelot({col}), '') <> camelot(?)"),
            })
        }
        (Kind::Text, op) => {
            if r.value.trim().is_empty() && !matches!(op, Op::Is | Op::IsNot) {
                return None;
            }
            params.push(Value::Text(r.value.trim().to_string()));
            let folded = format!("fold(COALESCE({col}, ''))");
            Some(match op {
                Op::Is => format!("{folded} = fold(?)"),
                Op::IsNot => format!("{folded} <> fold(?)"),
                Op::Contains => format!("instr({folded}, fold(?)) > 0"),
                Op::NotContains => format!("instr({folded}, fold(?)) = 0"),
                Op::StartsWith => format!("instr({folded}, fold(?)) = 1"),
                _ => {
                    params.pop();
                    return None;
                }
            })
        }
        (Kind::Number, op) => {
            let a = num(&r.value);
            let sql = match (op, a) {
                (Op::Is, Some(_)) => format!("{col} = ?"),
                (Op::IsNot, Some(_)) => format!("({col} IS NULL OR {col} <> ?)"),
                (Op::Greater, Some(_)) => format!("{col} > ?"),
                (Op::Less, Some(_)) => format!("{col} < ?"),
                (Op::Between, Some(lo)) => {
                    let hi = num(&r.value2)?;
                    params.push(Value::Real(lo.min(hi)));
                    params.push(Value::Real(lo.max(hi)));
                    return Some(format!("{col} BETWEEN ? AND ?"));
                }
                (Op::Never, _) if r.field == Field::PlayCount => return Some("t.play_count = 0".into()),
                _ => return None,
            };
            params.push(Value::Real(a?));
            Some(sql)
        }
        (Kind::Date, op) => {
            if op == Op::Never {
                return Some(format!("{col} IS NULL"));
            }
            let days = num(&r.value)?;
            params.push(Value::Integer(now - (days * 86_400.0) as i64));
            Some(match op {
                Op::InLastDays => format!("{col} >= ?"),
                Op::NotInLastDays => format!("({col} IS NULL OR {col} < ?)"),
                _ => {
                    params.pop();
                    return None;
                }
            })
        }
    }
}

fn order_sql(rules: &SmartRules) -> String {
    use Sort::*;
    match rules.sort {
        Artist => "t.album_artist COLLATE NOCASE, t.album COLLATE NOCASE, COALESCE(t.disc_no, 1), COALESCE(t.track_no, 9999), t.id".into(),
        Title => "t.title COLLATE NOCASE, t.id".into(),
        Album => "t.album COLLATE NOCASE, COALESCE(t.disc_no, 1), COALESCE(t.track_no, 9999), t.id".into(),
        // Stable pseudo-random order from the seed (changes only when the seed changes).
        Random => format!("((t.id * 2654435761 + {}) % 4294967291), t.id", rules.seed.rem_euclid(1 << 31)),
        AddedDesc => "t.added_at DESC, t.id".into(),
        PlaysDesc => "t.play_count DESC, t.last_played DESC, t.id".into(),
        RatingDesc => "t.rating DESC, t.play_count DESC, t.id".into(),
        LastPlayedDesc => "t.last_played IS NULL, t.last_played DESC, t.id".into(),
        YearDesc => "t.year IS NULL, t.year DESC, t.album COLLATE NOCASE, COALESCE(t.track_no, 9999), t.id".into(),
        BpmAsc => "t.bpm IS NULL, t.bpm, t.id".into(),
    }
}

/// Full query for the playlist's tracks, honouring sort and limit.
fn tracks_sql(rules: &SmartRules, cond: &str) -> String {
    let order = order_sql(rules);
    let cols: String = TRACK_COLUMNS.split(',').map(|c| format!("t.{}", c.trim())).collect::<Vec<_>>().join(", ");
    match rules.limit {
        None => format!("SELECT {cols} FROM tracks t WHERE {cond} ORDER BY {order}"),
        Some(Limit { value, unit: LimitUnit::Songs }) => {
            format!("SELECT {cols} FROM tracks t WHERE {cond} ORDER BY {order} LIMIT {}", value.max(0.0) as i64)
        }
        Some(Limit { value, unit }) => {
            let ms = (value.max(0.0) * if unit == LimitUnit::Hours { 3_600_000.0 } else { 60_000.0 }) as i64;
            // Running total in the chosen order; stop before the limit is exceeded.
            let plain: String = TRACK_COLUMNS.split(',').map(|c| c.trim().to_string()).collect::<Vec<_>>().join(", ");
            format!(
                "SELECT {plain} FROM (
                    SELECT {cols}, SUM(t.duration_ms) OVER (ORDER BY {order} ROWS UNBOUNDED PRECEDING) AS running
                    FROM tracks t WHERE {cond}
                 ) WHERE running <= {ms}"
            )
        }
    }
}

pub fn tracks(conn: &Connection, rules: &SmartRules, now: i64) -> rusqlite::Result<Vec<TrackRow>> {
    let cond = condition(rules, now);
    let mut stmt = conn.prepare(&tracks_sql(rules, &cond.sql))?;
    let rows = stmt.query_map(params_from_iter(cond.params.iter().map(|v| v as &dyn ToSql)), track_from_row)?;
    rows.collect()
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub count: usize,
    pub duration_ms: u64,
}

/// Match count while editing, after sort and limit.
pub fn preview(conn: &Connection, rules: &SmartRules, now: i64) -> rusqlite::Result<Preview> {
    let cond = condition(rules, now);
    let sql = format!("SELECT COUNT(*), COALESCE(SUM(duration_ms), 0) FROM ({})", tracks_sql(rules, &cond.sql));
    conn.query_row(&sql, params_from_iter(cond.params.iter().map(|v| v as &dyn ToSql)), |r| {
        Ok(Preview { count: r.get::<_, i64>(0)? as usize, duration_ms: r.get::<_, i64>(1)?.max(0) as u64 })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use rusqlite::params;

    const NOW: i64 = 1_800_000_000;
    const DAY: i64 = 86_400;

    fn library() -> Connection {
        let conn = db::open_in_memory().unwrap();
        // title, artist, genre, format, bpm, rating, plays, last_played, added_at, duration s, comment, year
        type Row<'a> = (&'a str, &'a str, &'a str, &'a str, Option<f64>, i64, i64, Option<i64>, i64, i64, Option<&'a str>, i64);
        let rows: [Row; 6] = [
            ("Alpha", "Björk", "House", "FLAC", Some(122.0), 5, 0, None, NOW - DAY, 300, Some("Warm-up Klassiker"), 1997),
            ("Beta", "Daft Punk", "House", "MP3", Some(126.0), 4, 3, Some(NOW - 2 * DAY), NOW - 40 * DAY, 240, None, 2001),
            ("Gamma", "Daft Punk", "Techno", "FLAC", Some(130.0), 2, 10, Some(NOW - 90 * DAY), NOW - 100 * DAY, 420, None, 2013),
            ("Delta", "Moderat", "House", "FLAC", Some(124.0), 0, 0, None, NOW - 2 * DAY, 360, None, 2016),
            ("Epsilon", "Moderat", "Ambient", "WAV", None, 3, 1, Some(NOW - 10 * DAY), NOW - 5 * DAY, 600, Some("Ende"), 2016),
            ("Zeta", "Air", "House", "MP3", Some(121.0), 4, 0, None, NOW - 3 * DAY, 200, None, 1998),
        ];
        for (i, (title, artist, genre, format, bpm, rating, plays, last, added, secs, comment, year)) in rows.iter().enumerate() {
            conn.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, genre, format, bpm, rating, play_count, last_played,
                                     added_at, duration_ms, comment, year, file_size, file_mtime)
                 VALUES (?1, ?2, ?3, ?3, 'X', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 0, 0)",
                params![format!("/m/{i}"), title, artist, genre, format, bpm, rating, plays, last, added, secs * 1000, comment, year],
            )
            .unwrap();
        }
        conn
    }

    fn rule(field: Field, op: Op, value: &str) -> Node {
        Node::Rule(Rule { field, op, value: value.into(), value2: String::new() })
    }

    fn between(field: Field, lo: &str, hi: &str) -> Node {
        Node::Rule(Rule { field, op: Op::Between, value: lo.into(), value2: hi.into() })
    }

    fn all(rules: Vec<Node>) -> SmartRules {
        SmartRules { root: Group { match_: Match::All, rules }, sort: Sort::Title, ..Default::default() }
    }

    fn titles(conn: &Connection, r: &SmartRules) -> Vec<String> {
        tracks(conn, r, NOW).unwrap().into_iter().map(|t| t.title).collect()
    }

    #[test]
    fn four_plus_stars() {
        let conn = library();
        assert_eq!(titles(&conn, &all(vec![rule(Field::Rating, Op::Greater, "3")])), ["Alpha", "Beta", "Zeta"]);
    }

    #[test]
    fn never_played() {
        let conn = library();
        assert_eq!(titles(&conn, &all(vec![rule(Field::LastPlayed, Op::Never, "")])), ["Alpha", "Delta", "Zeta"]);
        assert_eq!(titles(&conn, &all(vec![rule(Field::PlayCount, Op::Never, "")])), ["Alpha", "Delta", "Zeta"]);
    }

    #[test]
    fn template_bpm_house_never_played() {
        let conn = library();
        let r = all(vec![between(Field::Bpm, "128", "120"), rule(Field::Genre, Op::Is, "house"), rule(Field::LastPlayed, Op::Never, "")]);
        assert_eq!(titles(&conn, &r), ["Alpha", "Delta", "Zeta"]);
    }

    #[test]
    fn text_conditions_are_case_and_umlaut_insensitive() {
        let conn = library();
        assert_eq!(titles(&conn, &all(vec![rule(Field::Comment, Op::Contains, "warm-UP")])), ["Alpha"]);
        assert_eq!(titles(&conn, &all(vec![rule(Field::Artist, Op::Is, "bjoerk")])), ["Alpha"]);
        assert_eq!(titles(&conn, &all(vec![rule(Field::Artist, Op::StartsWith, "daft")])), ["Beta", "Gamma"]);
        // "does not contain" includes tracks without a comment.
        assert_eq!(titles(&conn, &all(vec![rule(Field::Comment, Op::NotContains, "ende")])).len(), 5);
        assert_eq!(titles(&conn, &all(vec![rule(Field::Genre, Op::IsNot, "House")])), ["Epsilon", "Gamma"]);
    }

    #[test]
    fn dates_relative_to_now() {
        let conn = library();
        assert_eq!(titles(&conn, &all(vec![rule(Field::AddedAt, Op::InLastDays, "7")])), ["Alpha", "Delta", "Epsilon", "Zeta"]);
        assert_eq!(titles(&conn, &all(vec![rule(Field::LastPlayed, Op::InLastDays, "14")])), ["Beta", "Epsilon"]);
        // Not played in the last 30 days includes never played.
        assert_eq!(titles(&conn, &all(vec![rule(Field::LastPlayed, Op::NotInLastDays, "30")])), ["Alpha", "Delta", "Gamma", "Zeta"]);
    }

    #[test]
    fn nested_any_group() {
        let conn = library();
        let r = all(vec![
            rule(Field::Format, Op::Is, "FLAC"),
            Node::Group(Group { match_: Match::Any, rules: vec![rule(Field::Artist, Op::Is, "Moderat"), rule(Field::Rating, Op::Is, "5")] }),
        ]);
        assert_eq!(titles(&conn, &r), ["Alpha", "Delta"]);
    }

    #[test]
    fn search_field_uses_the_index() {
        let conn = library();
        assert_eq!(titles(&conn, &all(vec![rule(Field::Search, Op::Contains, "bjork")])), ["Alpha"]);
        assert_eq!(titles(&conn, &all(vec![rule(Field::Search, Op::Contains, "daft pu")])), ["Beta", "Gamma"]);
    }

    #[test]
    fn incomplete_rules_are_ignored() {
        let conn = library();
        assert_eq!(titles(&conn, &all(vec![rule(Field::Bpm, Op::Greater, "")])).len(), 6);
        assert_eq!(titles(&conn, &all(vec![Node::Group(Group::default())])).len(), 6);
    }

    #[test]
    fn limits_and_sorting() {
        let conn = library();
        let mut r = all(vec![]);
        r.sort = Sort::PlaysDesc;
        r.limit = Some(Limit { value: 2.0, unit: LimitUnit::Songs });
        assert_eq!(titles(&conn, &r), ["Gamma", "Beta"]);
        // 10 minutes by play count: Gamma (7 min) fits, Beta (4 min) would exceed.
        r.limit = Some(Limit { value: 10.0, unit: LimitUnit::Minutes });
        assert_eq!(titles(&conn, &r), ["Gamma"]);
        assert_eq!(preview(&conn, &r, NOW).unwrap(), Preview { count: 1, duration_ms: 420_000 });
        r.limit = None;
        r.sort = Sort::Random;
        r.seed = 42;
        let first = titles(&conn, &r);
        assert_eq!(first, titles(&conn, &r));
        assert_eq!(first.len(), 6);
    }

    #[test]
    fn json_round_trip() {
        let r = all(vec![between(Field::Bpm, "120", "128"), Node::Group(Group { match_: Match::Any, rules: vec![] })]);
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"type\":\"rule\"") && json.contains("\"match\":\"all\""));
        assert_eq!(serde_json::from_str::<SmartRules>(&json).unwrap(), r);
    }
}
