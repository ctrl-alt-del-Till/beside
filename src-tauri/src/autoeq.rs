//! Headphone correction from AutoEq (github.com/jaakkopasanen/AutoEq, MIT): a search over its
//! index of measured headphones and the parametric profile of the chosen one.
//!
//! - The index (`results/INDEX.md`, every measurement) and the recommended list
//!   (`results/README.md`, the most accurate measurement per headphone) are downloaded once and
//!   kept in the app data folder; after 30 days they are fetched again (the old copy stays usable
//!   if that fails). Nothing is bundled with the app.
//! - A profile (`<name> ParametricEQ.txt`) is only downloaded when it is chosen.

use crate::errors::{err, err0};
use crate::playback::eq::{Correction, Filter, FilterKind, MAX_CORRECTION_FILTERS};
use crate::util::url_encode;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

const RAW: &str = "https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results/";
const MAX_AGE_S: i64 = 30 * 24 * 3600;
const MAX_HITS: usize = 40;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Measurement {
    /// Who measured it ("oratory1990", "crinacle", …).
    pub source: String,
    /// Measurement rig, if the index names one ("GRAS 43AG-7").
    pub rig: Option<String>,
    /// Folder below `results/`, decoded ("oratory1990/over-ear/Sennheiser HD 600").
    pub path: String,
    /// The most accurate measurement of this headphone (AutoEq's recommended list).
    pub recommended: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Headphone {
    pub name: String,
    /// Recommended first.
    pub measurements: Vec<Measurement>,
}

/// Percent-decoding of the index links (only %XX).
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `- [Name](./path) by Source[ on Rig]` → (name, decoded path, source, rig).
/// The link may contain parentheses of its own ("… (ANC Off)"), so it ends at the last ")" before " by".
fn parse_line(line: &str) -> Option<(String, String, Option<String>, Option<String>)> {
    let rest = line.strip_prefix("- [")?;
    let (name, rest) = rest.split_once("](./")?;
    let (link, by) = match rest.rfind(") by ") {
        Some(i) => (&rest[..i], Some(&rest[i + 5..])),
        None => (rest.strip_suffix(')')?, None),
    };
    let (source, rig) = match by {
        Some(b) => match b.split_once(" on ") {
            Some((s, r)) => (Some(s.trim().to_string()), Some(r.trim().to_string())),
            None => (Some(b.trim().to_string()), None),
        },
        None => (None, None),
    };
    Some((name.to_string(), decode(link), source, rig))
}

#[derive(Debug, Default)]
pub struct Index {
    headphones: Vec<Headphone>,
    /// Folded names, same order, for the search.
    keys: Vec<String>,
}

impl Index {
    pub fn parse(index_md: &str, recommended_md: &str) -> Self {
        let recommended: HashSet<String> = recommended_md.lines().filter_map(parse_line).map(|(_, path, _, _)| path).collect();
        let mut by_name: HashMap<String, usize> = HashMap::new();
        let mut headphones: Vec<Headphone> = Vec::new();
        for (name, path, source, rig) in index_md.lines().filter_map(parse_line) {
            let source = source.unwrap_or_else(|| path.split('/').next().unwrap_or_default().to_string());
            let m = Measurement { recommended: recommended.contains(&path), source, rig, path };
            match by_name.get(&name) {
                Some(&i) => headphones[i].measurements.push(m),
                None => {
                    by_name.insert(name.clone(), headphones.len());
                    headphones.push(Headphone { name, measurements: vec![m] });
                }
            }
        }
        for h in &mut headphones {
            // Stable: within each group the index order stays.
            h.measurements.sort_by_key(|m| !m.recommended);
        }
        let keys = headphones.iter().map(|h| crate::library::search::fold(&h.name)).collect();
        Self { headphones, keys }
    }

    /// Headphones whose name holds every word of the query (case, accents and spacing
    /// ignored: "hd600" finds "HD 600"); names starting with the query come first.
    pub fn search(&self, query: &str) -> Vec<Headphone> {
        let words: Vec<String> = crate::library::search::fold(query).split_whitespace().map(str::to_string).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let joined = squash(&words.join(""));
        let mut hits: Vec<(bool, usize)> = self
            .keys
            .iter()
            .enumerate()
            .filter(|(_, k)| words.iter().all(|w| k.contains(w.as_str())) || squash(k).contains(&joined))
            .map(|(i, k)| (!k.starts_with(words[0].as_str()), i))
            .collect();
        hits.sort();
        hits.into_iter().take(MAX_HITS).map(|(_, i)| self.headphones[i].clone()).collect()
    }
}

/// `Preamp: -6.3 dB` and `Filter 1: ON PK Fc 105 Hz Gain 6.5 dB Q 0.70` lines.
pub fn parse_profile(text: &str) -> Result<(f32, Vec<Filter>), String> {
    let mut preamp = 0.0;
    let mut filters = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("Preamp:") {
            preamp = v.trim().trim_end_matches("dB").trim().parse().unwrap_or(0.0);
            continue;
        }
        let Some((_, spec)) = line.split_once(':').filter(|(k, _)| k.starts_with("Filter")) else { continue };
        let t: Vec<&str> = spec.split_whitespace().collect();
        if t.first() != Some(&"ON") {
            continue;
        }
        let kind = match t.get(1) {
            Some(&"PK") | Some(&"PEQ") => FilterKind::Peak,
            Some(&"LSC") | Some(&"LS") => FilterKind::LowShelf,
            Some(&"HSC") | Some(&"HS") => FilterKind::HighShelf,
            _ => continue,
        };
        let value = |key: &str| t.iter().position(|x| *x == key).and_then(|i| t.get(i + 1)).and_then(|v| v.parse::<f32>().ok());
        if let (Some(freq), Some(gain_db), Some(q)) = (value("Fc"), value("Gain"), value("Q")) {
            filters.push(Filter { kind, freq, gain_db, q });
        }
    }
    if filters.is_empty() {
        return Err(err0("autoeq.no_filters"));
    }
    filters.truncate(MAX_CORRECTION_FILTERS);
    Ok((preamp, filters))
}

fn get_text(url: &str) -> Result<String, String> {
    let mut r = crate::util::http_agent(30).get(url).call().map_err(|e| err("autoeq.unreachable", e))?;
    let status = r.status().as_u16();
    if status != 200 {
        return Err(err("autoeq.http_status", status));
    }
    r.body_mut().with_config().limit(8 * 1024 * 1024).read_to_string().map_err(|e| err("autoeq.unreachable", e))
}

fn url_of(path: &str) -> String {
    path.split('/').map(url_encode).collect::<Vec<_>>().join("/")
}

/// A cached file, fetched again when missing or older than 30 days (the old copy if that fails).
fn cached(dir: &Path, file: &str) -> Result<String, String> {
    let path = dir.join(file);
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| (age.as_secs() as i64) < MAX_AGE_S);
    if !fresh {
        match get_text(&format!("{RAW}{file}")) {
            Ok(text) => {
                let _ = std::fs::create_dir_all(dir);
                let _ = std::fs::write(&path, &text);
                return Ok(text);
            }
            Err(e) if !path.exists() => return Err(e),
            Err(_) => {}
        }
    }
    std::fs::read_to_string(&path).map_err(|e| err("autoeq.unreachable", e))
}

static INDEX: Mutex<Option<std::sync::Arc<Index>>> = Mutex::new(None);

fn cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("autoeq"))
}

fn index(app: &AppHandle) -> Result<std::sync::Arc<Index>, String> {
    if let Some(i) = INDEX.lock().map_err(|e| e.to_string())?.clone() {
        return Ok(i);
    }
    let dir = cache_dir(app)?;
    let all = cached(&dir, "INDEX.md")?;
    let recommended = cached(&dir, "README.md").unwrap_or_default();
    let i = std::sync::Arc::new(Index::parse(&all, &recommended));
    *INDEX.lock().map_err(|e| e.to_string())? = Some(i.clone());
    Ok(i)
}

/// Headphones matching `query` (the index is downloaded on the first search).
#[tauri::command]
pub async fn autoeq_search(query: String, app: AppHandle) -> Result<Vec<Headphone>, String> {
    tauri::async_runtime::spawn_blocking(move || Ok(index(&app)?.search(&query))).await.map_err(|e| e.to_string())?
}

/// The parametric profile of one measurement, as a correction that is switched on.
#[tauri::command]
pub async fn autoeq_load(name: String, source: String, path: String) -> Result<Correction, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let file = path.rsplit('/').next().unwrap_or(&name).to_string();
        let text = get_text(&format!("{RAW}{}/{}", url_of(&path), url_encode(&format!("{file} ParametricEQ.txt"))))?;
        let (preamp_db, filters) = parse_profile(&text)?;
        Ok(Correction { enabled: true, name, source, path, preamp_db, filters })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX_MD: &str = "# Index\n\n\
- [Sennheiser HD 600](./oratory1990/over-ear/Sennheiser%20HD%20600) by oratory1990\n\
- [Sennheiser HD 600](./crinacle/GRAS%2043AG-7%20over-ear/Sennheiser%20HD%20600) by crinacle on GRAS 43AG-7\n\
- [Sennheiser HD 650](./Super%20Review/over-ear/Sennheiser%20HD%20650) by Super Review\n\
- [Sennheiser HD 650](./oratory1990/over-ear/Sennheiser%20HD%20650) by oratory1990\n\
- [1MORE Aero (ANC Off)](./HypetheSonics/GRAS%20RA0045%20in-ear/1MORE%20Aero%20(ANC%20Off)) by HypetheSonics on GRAS RA0045\n\
- [Allen & Heath XD-53](./Rtings/HMS%20II.3%20over-ear/Allen%20&%20Heath%20XD-53) by Rtings on HMS II.3\n";
    const README_MD: &str = "- [Sennheiser HD 600](./oratory1990/over-ear/Sennheiser%20HD%20600)\n\
- [Sennheiser HD 650](./oratory1990/over-ear/Sennheiser%20HD%20650)\n";

    #[test]
    fn index_lines_with_parentheses_rigs_and_recommendation() {
        let i = Index::parse(INDEX_MD, README_MD);
        let hd650 = &i.search("hd650")[0];
        assert_eq!(hd650.name, "Sennheiser HD 650");
        assert_eq!(hd650.measurements[0].source, "oratory1990", "recommended first");
        assert!(hd650.measurements[0].recommended && !hd650.measurements[1].recommended);
        let aero = &i.search("aero anc")[0];
        assert_eq!(aero.measurements[0].path, "HypetheSonics/GRAS RA0045 in-ear/1MORE Aero (ANC Off)");
        assert_eq!(aero.measurements[0].rig.as_deref(), Some("GRAS RA0045"));
        assert_eq!(i.search("sennheiser hd 6").len(), 2);
        assert!(i.search("").is_empty());
        assert_eq!(url_of("Rtings/HMS II.3 over-ear/Allen & Heath XD-53"), "Rtings/HMS%20II.3%20over-ear/Allen%20%26%20Heath%20XD-53");
    }

    #[test]
    fn parametric_profile() {
        let text = "Preamp: -6.3 dB\nFilter 1: ON LSC Fc 105 Hz Gain 6.5 dB Q 0.70\nFilter 2: ON PK Fc 125 Hz Gain -2.7 dB Q 0.55\n\
                    Filter 3: OFF PK Fc 200 Hz Gain 1.0 dB Q 1.00\nFilter 4: ON HSC Fc 10000 Hz Gain -3.1 dB Q 0.70\n";
        let (pre, f) = parse_profile(text).unwrap();
        assert_eq!(pre, -6.3);
        assert_eq!(f.len(), 3);
        assert_eq!(f[0], Filter { kind: FilterKind::LowShelf, freq: 105.0, gain_db: 6.5, q: 0.7 });
        assert_eq!(f[2].kind, FilterKind::HighShelf);
        assert!(parse_profile("nothing here").is_err());
    }

    /// Against the real AutoEq files: `cargo test -- --ignored autoeq_live --nocapture`
    #[test]
    #[ignore]
    fn autoeq_live() {
        let i = Index::parse(&get_text(&format!("{RAW}INDEX.md")).unwrap(), &get_text(&format!("{RAW}README.md")).unwrap());
        let h = &i.search("HD 600")[0];
        println!("{h:#?}");
        let m = &h.measurements[0];
        let file = m.path.rsplit('/').next().unwrap();
        let text = get_text(&format!("{RAW}{}/{}", url_of(&m.path), url_encode(&format!("{file} ParametricEQ.txt")))).unwrap();
        println!("{:?}", parse_profile(&text).unwrap());
    }
}
