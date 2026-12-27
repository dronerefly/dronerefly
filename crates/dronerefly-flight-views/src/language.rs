//! The language of the names of the maps: that of the system, or of the browser.

use std::sync::OnceLock;

use dronerefly_map::Language;

static LANGUAGE: OnceLock<Language> = OnceLock::new();

/// Names the maps in the language of a locale, such as `fr-FR`, rather than the system's: once,
/// before the first map
pub fn set_map_language(locale: &str) {
    let _ = LANGUAGE.set(written(Language::of(locale)));
}

pub(crate) fn map_language() -> Language {
    LANGUAGE
        .get_or_init(|| {
            let locale = sys_locale::get_locale().unwrap_or_default();
            written(Language::of(&locale))
        })
        .clone()
}

/// In the letters there are fonts for
fn written(language: Language) -> Language {
    if cfg!(all(feature = "system-fonts", not(target_arch = "wasm32"))) {
        language
    } else {
        language.in_alphabets()
    }
}
