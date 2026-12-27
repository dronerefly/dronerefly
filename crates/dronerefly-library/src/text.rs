//! Text as it is searched, and names as files can have them.

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// In lower case, without accents
pub fn fold(text: &str) -> String {
    let plain = text.nfkd().filter(|c| !is_combining_mark(*c));
    plain.collect::<String>().to_lowercase()
}

/// The longest name kept, in bytes: file systems stop at 255, and a hash may follow it
const MAX_NAME: usize = 180;

/// The name of a file any system can write, from one that may come from anywhere: no folder in
/// it, and none of the characters and names Windows refuses
pub fn file_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let allowed = |c: char| match c {
        '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
        c if c.is_control() => '_',
        c => c,
    };
    let name: String = name.chars().map(allowed).collect();
    // Neither a hidden file, nor an end Windows drops
    let name = name.trim_start_matches(['.', ' ']);
    let name = name.trim_end_matches(['.', ' ']);
    let (stem, extension) = split(name);
    let extension = cut(extension, 20);
    let stem = cut(stem, MAX_NAME - extension.len());
    let stem = match stem {
        "" => "flight",
        stem => stem,
    };
    let device = stem.split('.').next().unwrap_or_default().trim_end();
    let device = device.to_ascii_uppercase();
    let numbered = |prefix| {
        let number = device.strip_prefix(prefix);
        number.is_some_and(|n: &str| n.chars().count() == 1)
    };
    let reserved = matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || numbered("COM")
        || numbered("LPT");
    let before = if reserved { "_" } else { "" };
    format!("{before}{stem}{extension}")
}

/// The name with a part of a hash, for the second file of that name
#[cfg(not(target_arch = "wasm32"))]
pub fn with_hash(name: &str, hash: &str) -> String {
    let (stem, extension) = split(name);
    format!("{stem}-{hash}{extension}")
}

/// The extension with its dot, empty without one
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

fn cut(text: &str, bytes: usize) -> &str {
    let mut end = text.len().min(bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_searched_without_case_nor_accents() {
        assert_eq!(fold("Forêt de Fontainebleau"), "foret de fontainebleau");
        // The same letter in one character or two
        assert_eq!(fold("\u{c9}T\u{c9}"), fold("E\u{301}te\u{301}"));
        assert_eq!(fold("ÅNGSTRÖM"), "angstrom");
        assert_eq!(fold("Полёт"), fold("ПОЛЕТ"));
    }

    #[test]
    fn a_name_is_kept_when_every_system_can_write_it() {
        let name = "DJIFlightRecord_2026-12-01_[10-12-00].txt";
        assert_eq!(file_name(name), name);
        assert_eq!(file_name("Forêt n°2.csv"), "Forêt n°2.csv");
        assert_eq!(file_name("../../etc/passwd"), "passwd");
        assert_eq!(file_name(r"C:\logs\a:b?.txt"), "a_b_.txt");
        assert_eq!(file_name(".."), "flight");
        assert_eq!(file_name(""), "flight");
        assert_eq!(file_name(".hidden"), "hidden");
        assert_eq!(file_name("log.txt. "), "log.txt");
        assert_eq!(file_name("a\0b\n.txt"), "a_b_.txt");
        assert_eq!(file_name("nul.txt"), "_nul.txt");
        assert_eq!(file_name("COM1.a.txt"), "_COM1.a.txt");
        assert_eq!(file_name("complete.txt"), "complete.txt");
        let long = file_name(&format!("{}.txt", "é".repeat(300)));
        assert!(long.len() <= MAX_NAME && long.ends_with("é.txt"));
        assert_eq!(with_hash("a.b.txt", "9f2c"), "a.b-9f2c.txt");
        assert_eq!(with_hash("log", "9f2c"), "log-9f2c");
    }
}
