//! The short sounds that go with what the app tells.

use std::rc::Rc;

use nsh_core::element::{Sound, load_sound};
use nsh_core::prelude::*;

use crate::settings::settings;

/// They go with what shows, and never lead it
const VOLUME: f32 = 0.6;

/// What a notice is about, which tells its sound
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Done,
    /// Taken away, or stopped, as the user asked
    Gone,
    /// Done, but worth a look
    Warning,
    Failed,
}

impl Tone {
    const ALL: [Tone; 4] = [Tone::Done, Tone::Gone, Tone::Warning, Tone::Failed];

    fn file(self) -> &'static [u8] {
        match self {
            Tone::Done => include_bytes!("../assets/sounds/success.wav"),
            Tone::Gone => include_bytes!("../assets/sounds/close.wav"),
            Tone::Warning => include_bytes!("../assets/sounds/warning.wav"),
            Tone::Failed => include_bytes!("../assets/sounds/error.wav"),
        }
    }
}

/// Those loaded, held for as long as the app runs
#[derive(Clone, Default)]
struct Loaded(Rc<Vec<(Tone, Sound)>>);

/// Loads them ahead of the first one played. Where nothing plays sound, the app is silent.
pub fn load() {
    let loaded = global::<Loaded>();
    spawn(async move {
        let mut sounds = Vec::new();
        for tone in Tone::ALL {
            if let Ok(sound) = load_sound(tone.file()).await {
                sounds.push((tone, sound));
            }
        }
        loaded.set(Loaded(Rc::new(sounds)));
    });
}

/// Nothing when the user turned them off
pub fn play(tone: Tone) {
    if settings().silent.get_untracked() {
        return;
    }
    let loaded = untracked(|| global::<Loaded>().get());
    if let Some((_, sound)) = loaded.0.iter().find(|(of, _)| *of == tone) {
        sound.play(VOLUME, 1.0);
    }
}
