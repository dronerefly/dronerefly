//! The window: the playback, and the map.

use std::rc::Rc;
use std::sync::Arc;

use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

use crate::look::{self, button, clock};
use crate::map::map;
use crate::player::Player;

/// The flight shown until one can be opened
const EXAMPLE: &[u8] = include_bytes!("../../app/assets/examples/rockies.refly");

/// The root of the app
#[component]
pub fn App() -> impl IntoElement {
    let flight = dronerefly_format::read(EXAMPLE).expect("the example is a flight file");
    let player = Player::new(Arc::new(flight));
    app_window()
        .id("main")
        .title("DroneRefly")
        .content(move || {
            view()
                .flex_1()
                .bg(rgb(look::BACKGROUND))
                .child(playback(&player))
                .child(map(&player))
        })
}

fn playback(player: &Rc<Player>) -> View {
    let (playhead, playing) = (player.playhead, player.playing);
    let end = clock(player.flight.end());
    let time = computed(move || clock(playhead.get()));
    let toggled = player.clone();
    view()
        .flex_row()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(look::LINE))
        .child(button(
            "play",
            move || SharedString::from(if playing.get() { "Pause" } else { "Play" }),
            move || toggled.toggle(),
        ))
        .child(
            text(move || format!("{} of {end}", time.get()))
                .text_sm()
                .tabular_nums()
                .text_color(rgb(look::INK)),
        )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::time::Duration;

    use nsh_engine::{EngineConfig, Root};
    use nsh_testing::Headless;

    use super::*;

    fn open() -> Headless {
        let mut app = Headless::start(EngineConfig::new(Root::of::<App>())).unwrap();
        app.wait_for("0:00.0 of 8:03.5").unwrap();
        app
    }

    #[test]
    fn the_flight_plays_then_pauses() {
        let mut app = open();
        app.press("Play").unwrap();
        app.wait_for("Pause").unwrap();
        app.wait_for_gone("0:00.0 of 8:03.5", Duration::from_secs(5))
            .unwrap();
        app.press("Pause").unwrap();
        app.wait_for("Play").unwrap();
    }

    #[test]
    fn the_credits_are_those_of_the_land_shown() {
        const IMAGERY: &str = "Esri, Maxar, Earthstar Geographics, and the GIS User Community";
        let mut app = open();
        app.wait_for(&format!("{IMAGERY}, Mapterhorn")).unwrap();
        app.press("Map").unwrap();
        // The map's own are owed once its tiles came, and none comes in the tests
        app.wait_for("Mapterhorn").unwrap();
        app.press("Satellite").unwrap();
        app.wait_for(&format!("{IMAGERY}, Mapterhorn")).unwrap();
    }
}
