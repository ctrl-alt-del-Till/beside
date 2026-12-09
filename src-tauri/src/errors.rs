//! User-facing errors go to the frontend as codes, "err:<code>" or "err:<code>:<detail>", and are
//! translated there (src/i18n, `errors`). Several detail values are separated by U+001F.
//! Technical messages from libraries stay as they are (they are English anyway).

use std::fmt::Display;

pub const SEP: char = '\u{1f}';

pub fn err0(code: &str) -> String {
    format!("err:{code}")
}

pub fn err(code: &str, detail: impl Display) -> String {
    format!("err:{code}:{detail}")
}

pub fn err2(code: &str, a: impl Display, b: impl Display) -> String {
    format!("err:{code}:{a}{SEP}{b}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(err0("x.y"), "err:x.y");
        assert_eq!(err("library.folder_not_found", r"D:\Musik"), r"err:library.folder_not_found:D:\Musik");
        assert_eq!(err2("tags.not_a_number", "year", "neunzehn"), "err:tags.not_a_number:year\u{1f}neunzehn");
    }
}
