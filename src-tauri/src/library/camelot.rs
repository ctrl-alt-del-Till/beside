//! Musical keys on the Camelot wheel: parsing the many notations found in tags and the
//! harmonic rules DJs mix by.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Camelot {
    /// 1..=12
    pub number: u8,
    /// A = minor, B = major
    pub minor: bool,
}

impl Camelot {
    pub fn code(self) -> String {
        format!("{}{}", self.number, if self.minor { 'A' } else { 'B' })
    }

    fn from_pitch(pc: u8, minor: bool) -> Self {
        // Major keys: C = 8B, each fifth up is one step clockwise. Minor keys share the number
        // of their relative major (three semitones up).
        let major_pc = if minor { (pc + 3) % 12 } else { pc };
        let number = ((major_pc as u32 * 7) % 12 + 7) % 12 + 1;
        Camelot { number: number as u8, minor }
    }

    fn step(self, by: i8) -> Self {
        let n = (self.number as i8 - 1 + by).rem_euclid(12) + 1;
        Camelot { number: n as u8, minor: self.minor }
    }
}

/// How two keys go together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Relation {
    Same,
    /// One step on the wheel (a fifth up or down).
    Adjacent,
    /// Same number, A ↔ B (relative major/minor).
    Relative,
}

pub fn relation(a: Camelot, b: Camelot) -> Option<Relation> {
    if a == b {
        Some(Relation::Same)
    } else if a.minor == b.minor && (a.step(1) == b || a.step(-1) == b) {
        Some(Relation::Adjacent)
    } else if a.number == b.number {
        Some(Relation::Relative)
    } else {
        None
    }
}

/// All keys that mix with `k`: itself, both neighbours and the relative key.
pub fn compatible(k: Camelot) -> [Camelot; 4] {
    [k, k.step(1), k.step(-1), Camelot { number: k.number, minor: !k.minor }]
}

/// Reads a key in Camelot ("8A", "08a"), Open Key ("1m", "1d") or note notation
/// ("Am", "A minor", "a-Moll", "C#", "Db major", "F♯m", "Bbmin").
pub fn parse(raw: &str) -> Option<Camelot> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_lowercase();

    // Camelot / Open Key: digits + one letter.
    let digits: String = lower.chars().take_while(char::is_ascii_digit).collect();
    if !digits.is_empty() {
        let rest = lower[digits.len()..].trim();
        let n: u8 = digits.parse().ok().filter(|n| (1..=12).contains(n))?;
        return match rest {
            "a" => Some(Camelot { number: n, minor: true }),
            "b" => Some(Camelot { number: n, minor: false }),
            // Open Key: 1d = C major (8B), 1m = A minor (8A).
            "m" => Some(Camelot { number: (n + 6) % 12 + 1, minor: true }),
            "d" => Some(Camelot { number: (n + 6) % 12 + 1, minor: false }),
            _ => None,
        };
    }

    // Note name.
    let mut chars = s.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    let base: i8 = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        'H' => 11, // German B
        _ => return None,
    };
    let rest: String = chars.collect();
    let mut rest = rest.as_str();
    let mut shift: i8 = 0;
    // Accidentals: "#", "♯", "b", "♭"; German "is" (sharp), "es"/"s" (flat, "Es", "As").
    // A mode word never starts with "b", "i", "e" or "s", so these are unambiguous.
    loop {
        if let Some(r) = rest.strip_prefix(['#', '♯']) {
            shift += 1;
            rest = r;
        } else if let Some(r) = rest.strip_prefix(['b', '♭']) {
            shift -= 1;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("is") {
            shift += 1;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("es") {
            shift -= 1;
            rest = r;
        } else if matches!(letter, 'A' | 'E') && shift == 0 && rest.starts_with('s') {
            shift -= 1;
            rest = &rest[1..];
        } else {
            break;
        }
    }
    let mode = rest.trim().trim_start_matches(['-', ' ']).to_lowercase();
    let minor = match mode.as_str() {
        "" | "maj" | "major" | "dur" | "ma" => false,
        "m" | "min" | "minor" | "moll" | "mi" => true,
        _ => return None,
    };
    // A lowercase note without a mode is the German minor convention ("a" = a-Moll).
    let minor = minor || (mode.is_empty() && s.chars().next().is_some_and(char::is_lowercase));
    let pc = (base + shift).rem_euclid(12) as u8;
    Some(Camelot::from_pitch(pc, minor))
}

/// Camelot code of a tag value, `None` if it is not a key.
pub fn code(raw: &str) -> Option<String> {
    parse(raw).map(Camelot::code)
}

/// Same tempo within ±`pct` percent, also at half or double speed.
pub fn bpm_fits(a: f64, b: f64, pct: f64) -> bool {
    if a <= 0.0 || b <= 0.0 {
        return false;
    }
    [b, b * 2.0, b / 2.0].iter().any(|x| ((x - a) / a).abs() * 100.0 <= pct)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(raw: &str) -> String {
        code(raw).unwrap_or_else(|| panic!("{raw} not parsed"))
    }

    #[test]
    fn note_names_on_the_wheel() {
        // The full wheel, minor and major.
        let minor = ["Abm", "Ebm", "Bbm", "Fm", "Cm", "Gm", "Dm", "Am", "Em", "Bm", "F#m", "Dbm"];
        let major = ["B", "F#", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E"];
        for (i, k) in minor.iter().enumerate() {
            assert_eq!(c(k), format!("{}A", i + 1), "{k}");
        }
        for (i, k) in major.iter().enumerate() {
            assert_eq!(c(k), format!("{}B", i + 1), "{k}");
        }
    }

    #[test]
    fn notations() {
        assert_eq!(c("A minor"), "8A");
        assert_eq!(c("a-Moll"), "8A");
        assert_eq!(c("a"), "8A", "lowercase = minor");
        assert_eq!(c("C Major"), "8B");
        assert_eq!(c("C-Dur"), "8B");
        assert_eq!(c("G#m"), "1A");
        assert_eq!(c("F♯m"), "11A");
        assert_eq!(c("Bbmin"), "3A");
        assert_eq!(c("Bb"), "6B");
        assert_eq!(c("Fis-Moll"), "11A");
        assert_eq!(c("Es-Dur"), "5B");
        assert_eq!(c("H-Moll"), "10A");
        assert_eq!(c("8A"), "8A");
        assert_eq!(c("08b"), "8B");
        assert_eq!(c("1m"), "8A", "Open Key");
        assert_eq!(c("1d"), "8B", "Open Key");
        assert_eq!(c("6m"), "1A", "Open Key");
        assert_eq!(code(""), None);
        assert_eq!(code("13A"), None);
        assert_eq!(code("Xm"), None);
        assert_eq!(code("energy 7"), None);
    }

    #[test]
    fn relations_and_compatible_keys() {
        let k = |s: &str| parse(s).unwrap();
        assert_eq!(relation(k("8A"), k("8A")), Some(Relation::Same));
        assert_eq!(relation(k("8A"), k("9A")), Some(Relation::Adjacent));
        assert_eq!(relation(k("12A"), k("1A")), Some(Relation::Adjacent), "wraps around");
        assert_eq!(relation(k("8A"), k("8B")), Some(Relation::Relative));
        assert_eq!(relation(k("8A"), k("9B")), None);
        assert_eq!(relation(k("8A"), k("10A")), None);
        let codes: Vec<String> = compatible(k("1A")).iter().map(|c| c.code()).collect();
        assert_eq!(codes, vec!["1A", "2A", "12A", "1B"]);
    }

    #[test]
    fn bpm_window() {
        assert!(bpm_fits(120.0, 126.0, 6.0));
        assert!(!bpm_fits(120.0, 128.0, 6.0));
        assert!(bpm_fits(120.0, 62.0, 6.0), "half time");
        assert!(bpm_fits(87.0, 172.0, 6.0), "double time");
        assert!(!bpm_fits(0.0, 120.0, 6.0));
    }
}
