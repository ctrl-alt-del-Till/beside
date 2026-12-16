//! Release type of an album (album, EP, single, live, compilation) for the artist page.
//! From the MusicBrainz tag (`RELEASETYPE`, "MusicBrainz Album Type", e.g. "album; live") or the
//! compilation flag; without them only clear hints in the title count ("… - EP", "Live at …").
//! Track count and length are not used: an incomplete album would look like an EP.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReleaseKind {
    Album,
    Ep,
    Single,
    Live,
    Compilation,
}

/// What the scanner stores: the tag's value, or "compilation" if only the flag is set.
pub fn stored(raw: Option<&str>, compilation_flag: bool) -> Option<String> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => Some(r.to_lowercase()),
        None if compilation_flag => Some("compilation".into()),
        None => None,
    }
}

/// Kind from the stored tag value: secondary types (compilation, live) win over the primary one.
fn from_tag(value: &str) -> Option<ReleaseKind> {
    let parts: Vec<String> = value
        .split([';', '/', ',', '\0'])
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    let has = |w: &str| parts.iter().any(|p| p == w);
    if has("compilation") || has("dj-mix") || has("mixtape/street") {
        Some(ReleaseKind::Compilation)
    } else if has("live") {
        Some(ReleaseKind::Live)
    } else if has("ep") {
        Some(ReleaseKind::Ep)
    } else if has("single") {
        Some(ReleaseKind::Single)
    } else if has("album") || has("soundtrack") || has("remix") || has("broadcast") || has("other") {
        Some(ReleaseKind::Album)
    } else {
        None
    }
}

/// Clear hints in the album title (iTunes style "Title - EP", "Live at …", "Greatest Hits").
fn from_title(title: &str) -> Option<ReleaseKind> {
    let t = title.trim().to_lowercase();
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let last = words.last().copied().unwrap_or("");
    if last == "ep" || t.contains("(ep)") || t.contains("[ep]") {
        return Some(ReleaseKind::Ep);
    }
    if last == "single" && (t.ends_with("- single") || t.ends_with("(single)") || t.ends_with("[single]")) {
        return Some(ReleaseKind::Single);
    }
    let live = words.windows(2).any(|w| w[0] == "live" && matches!(w[1], "at" | "in" | "from" | "aus" | "im" | "on"))
        || last == "live"
        || words.contains(&"unplugged");
    if live {
        return Some(ReleaseKind::Live);
    }
    let best_of = t.contains("greatest hits") || t.contains("best of") || t.contains("the very best") || t.contains("essential")
        || t.contains("anthology") || t.contains("the collection") || t.contains("das beste");
    best_of.then_some(ReleaseKind::Compilation)
}

/// Kind of an album from its tracks' stored values (the most common tagged one) and its title.
pub fn classify<'a>(stored: impl IntoIterator<Item = Option<&'a str>>, title: &str) -> ReleaseKind {
    let mut counts: std::collections::HashMap<ReleaseKind, usize> = std::collections::HashMap::new();
    for kind in stored.into_iter().flatten().filter_map(from_tag) {
        *counts.entry(kind).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(k, _)| k)
        .or_else(|| from_title(title))
        .unwrap_or(ReleaseKind::Album)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ReleaseKind::*;

    #[test]
    fn tag_values_with_secondary_types() {
        assert_eq!(classify([Some("album")], "X"), Album);
        assert_eq!(classify([Some("album; live")], "X"), Live);
        assert_eq!(classify([Some("album/compilation")], "X"), Compilation);
        assert_eq!(classify([Some("ep")], "X"), Ep);
        assert_eq!(classify([Some("single")], "X"), Single);
        assert_eq!(classify([Some("soundtrack")], "X"), Album);
    }

    #[test]
    fn tag_wins_over_title_and_majority_counts() {
        assert_eq!(classify([Some("album")], "Live at Leeds"), Album);
        assert_eq!(classify([Some("ep"), Some("ep"), Some("album")], "X"), Ep);
        assert_eq!(classify([None, Some("single"), None], "X"), Single);
    }

    #[test]
    fn title_hints_without_tag() {
        assert_eq!(classify([None], "Blue Monday - EP"), Ep);
        assert_eq!(classify([None], "Something (EP)"), Ep);
        assert_eq!(classify([None], "Song - Single"), Single);
        assert_eq!(classify([None], "Live at Wembley"), Live);
        assert_eq!(classify([None], "MTV Unplugged in New York"), Live);
        assert_eq!(classify([None], "Alive"), Album);
        assert_eq!(classify([None], "Live Forever (Remastered)"), Album);
        assert_eq!(classify([None], "Greatest Hits"), Compilation);
        assert_eq!(classify([None], "Steps"), Album);
        assert_eq!(classify([None], "Single Ladies"), Album);
    }

    #[test]
    fn stored_value_from_flag() {
        assert_eq!(stored(Some(" Album; Live "), false).as_deref(), Some("album; live"));
        assert_eq!(stored(None, true).as_deref(), Some("compilation"));
        assert_eq!(stored(Some(""), false), None);
    }
}
