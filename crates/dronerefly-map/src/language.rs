//! The language the names of the map are read in: which of the names of a place is written.

/// A reader's language, by the names of vector tiles in it and the writings read with it. By
/// default none: the names in Latin letters, where they have them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Language {
    /// What names in it end with in the tiles, `fr` or `zh-Hans`: the first is preferred
    codes: Vec<String>,
    /// Read beside the Latin letters, which every reader is taken to know
    writings: Vec<Writing>,
}

/// The writings whose letters stand one after the other: those a map writes along a road
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Writing {
    Latin,
    Greek,
    Cyrillic,
    Han,
    Kana,
    Hangul,
}

impl Writing {
    /// Of a letter; none for those of other writings
    fn of(letter: char) -> Option<Writing> {
        Some(match u32::from(letter) {
            0x41..=0x24F | 0x250..=0x2FF | 0x1E00..=0x1EFF => Writing::Latin,
            0x370..=0x3FF | 0x1F00..=0x1FFF => Writing::Greek,
            0x400..=0x52F => Writing::Cyrillic,
            0x3005..=0x3007 | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => Writing::Han,
            0x2_0000..=0x3_FFFF => Writing::Han,
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => Writing::Kana,
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7A3 => Writing::Hangul,
            _ => return None,
        })
    }
}

impl Language {
    /// Of a locale, as systems and browsers write them: `fr-CH`, `zh-Hant-TW`, `pt_BR.UTF-8`
    pub fn of(locale: &str) -> Self {
        let locale = locale.split(['.', '@']).next().unwrap_or_default();
        let mut parts = locale.split(['-', '_']);
        let language = parts.next().unwrap_or_default().to_ascii_lowercase();
        if !(2..=3).contains(&language.len()) || !language.chars().all(|c| c.is_ascii_lowercase()) {
            return Language::default();
        }
        let rest: Vec<String> = parts.map(str::to_ascii_lowercase).collect();
        let has = |part: &str| rest.iter().any(|other| other == part);
        let codes: &[&str] = match language.as_str() {
            "zh" | "yue" => {
                let traditional = ["hant", "tw", "hk", "mo"].iter().any(|part| has(part));
                match (traditional || language == "yue") && !has("hans") {
                    true => &["zh-Hant", "zh"],
                    false => &["zh-Hans", "zh"],
                }
            }
            // Norwegian, whose names are under both
            "nb" | "nn" | "no" => &[&language, "no", "nb"],
            language => &[language],
        };
        let writings: &[Writing] = match language.as_str() {
            "zh" | "yue" => &[Writing::Han],
            "ja" => &[Writing::Han, Writing::Kana],
            "ko" => &[Writing::Hangul],
            "el" => &[Writing::Greek],
            "sr" if has("latn") => &[],
            "be" | "bg" | "kk" | "ky" | "mk" | "mn" | "ru" | "sr" | "tg" | "uk" => {
                &[Writing::Cyrillic]
            }
            _ => &[],
        };
        Language {
            codes: codes.iter().map(|&code| code.to_owned()).collect(),
            writings: writings.to_vec(),
        }
    }

    /// For a host whose fonts have no Chinese, Japanese nor Korean
    #[must_use]
    pub fn in_alphabets(mut self) -> Self {
        let far = [Writing::Han, Writing::Kana, Writing::Hangul];
        self.writings.retain(|writing| !far.contains(writing));
        self
    }

    pub(crate) fn codes(&self) -> impl Iterator<Item = &str> {
        self.codes.iter().map(String::as_str)
    }

    /// Whether a name is only in letters its reader knows
    pub(crate) fn reads(&self, name: &str) -> bool {
        name.chars()
            .filter(|letter| letter.is_alphabetic())
            .all(|letter| match Writing::of(letter) {
                Some(Writing::Latin) => true,
                Some(writing) => self.writings.contains(&writing),
                None => false,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locale_tells_the_names_and_the_writings() {
        let codes = |locale: &str| Language::of(locale).codes.join(" ");
        assert_eq!(codes("fr-CH"), "fr");
        assert_eq!(codes("pt_BR.UTF-8"), "pt");
        assert_eq!(codes("zh-CN"), "zh-Hans zh");
        assert_eq!(codes("zh-Hans-HK"), "zh-Hans zh");
        assert_eq!(codes("zh-Hant-TW"), "zh-Hant zh");
        assert_eq!(codes("zh_HK"), "zh-Hant zh");
        for none in ["", "C", "C.UTF-8", "POSIX", "é"] {
            assert_eq!(Language::of(none), Language::default(), "{none}");
        }
    }

    #[test]
    fn a_reader_knows_the_latin_letters_and_those_of_the_language() {
        let reads = |locale: &str, name: &str| Language::of(locale).reads(name);
        assert!(reads("zh-CN", "北京") && reads("zh-CN", "G4 高速") && reads("zh-CN", "Łódź"));
        assert!(!reads("fr", "北京") && !reads("fr", "中環 Central") && reads("fr", "Đà Nẵng 2"));
        assert!(reads("ja", "東京スカイツリー") && !reads("zh", "スカイ"));
        assert!(reads("ko", "서울") && !reads("ko", "北京"));
        assert!(reads("ru", "Москва") && !reads("sr-Latn", "Београд"));
        assert!(!reads("ar", "القاهرة"));
        assert!(!Language::of("zh").in_alphabets().reads("北京"));
        assert!(Language::of("ru").in_alphabets().reads("Москва"));
    }
}
