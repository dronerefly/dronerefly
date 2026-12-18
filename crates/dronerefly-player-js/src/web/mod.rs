//! The classes JavaScript sees. The typed API of `PLAYER_API.d.ts` is written over them, in the
//! next step: these are as few as the page needs to try the engine.

mod canvas;
mod page;
mod wake;

use std::sync::Arc;

use dronerefly_parquet::FileError;
use dronerefly_player::theme::Choice;
use dronerefly_player::units::Units;
use dronerefly_player::{PlayerOptions, Settings};
use dronerefly_session::Call;
use serde::Deserialize;
use serde_json::json;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::kind::Kind;
use page::{has_page, start, with_page, Gpu};

/// An error with its code, as the API's
fn js_error(code: &str, message: &str) -> JsValue {
    let error = js_sys::Error::new(message);
    let _ = js_sys::Reflect::set(&error, &"code".into(), &code.into());
    error.into()
}

fn destroyed() -> JsValue {
    js_error("destroyed", "this player was destroyed")
}

/// What `createPlayer` is given, all optional
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    theme: Option<Choice>,
    units: Option<Units>,
}

/// A player: its flight, its clock and its views. The page's engine starts with the first.
#[wasm_bindgen(js_name = createPlayer)]
pub async fn create_player(options: JsValue) -> Result<Player, JsValue> {
    let options: Options = match options.is_undefined() || options.is_null() {
        true => Options::default(),
        false => serde_wasm_bindgen::from_value(options)
            .map_err(|error| js_error("options", &error.to_string()))?,
    };
    if !has_page() {
        // A panic says where in the console, before the trap
        std::panic::set_hook(Box::new(|info| {
            web_sys::console::error_1(&info.to_string().into())
        }));
        let gpu = Gpu::new()
            .await
            .map_err(|error| js_error("no_gpu", &error))?;
        start(gpu);
    }
    let settings = Settings {
        theme: options.theme.unwrap_or_default(),
        units: options.units.unwrap_or_default(),
        ..Settings::default()
    };
    let id = with_page(|page| {
        let options = PlayerOptions {
            settings,
            ..PlayerOptions::default()
        };
        let player = dronerefly_player::Player::new(&page.ctx, Default::default(), options);
        page.add(player)
    });
    id.map(|id| Player { id }).ok_or_else(destroyed)
}

#[wasm_bindgen]
pub struct Player {
    id: u32,
}

impl Player {
    fn with<R>(&self, f: impl FnOnce(&mut page::Slot) -> R) -> Result<R, JsValue> {
        with_page(|page| page.slot(self.id).map(f))
            .flatten()
            .ok_or_else(destroyed)
    }

    fn command(&self, id: &str, params: serde_json::Value) -> Result<(), JsValue> {
        let result = self.with(|slot| {
            let result = slot.player.execute(Call::new(id, params));
            slot.all_due();
            result
        })?;
        match result {
            Some(Err(error)) => Err(js_error("command", &error.for_people())),
            _ => Ok(()),
        }
    }
}

#[wasm_bindgen]
impl Player {
    /// Replaces the flight with that of a `.refly`
    pub fn open(&self, refly: &[u8]) -> Result<(), JsValue> {
        let flight = dronerefly_parquet::read(refly).map_err(|error| {
            let code = match error {
                FileError::NotAFlight => "not_refly",
                FileError::TooRecent { .. } => "unsupported_version",
                _ => "damaged",
            };
            js_error(code, &format!("{error}"))
        })?;
        self.with(|slot| {
            slot.player.session.set_flight(Arc::new(flight));
            slot.all_due();
        })
    }

    pub fn close(&self) -> Result<(), JsValue> {
        self.with(|slot| {
            slot.player.session.close_flight();
            slot.all_due();
        })
    }

    /// Draws a view in a canvas, sized by the page: `map`, `chart_height`, `events`, `timeline`…
    pub fn mount(&self, canvas: HtmlCanvasElement, kind: &str) -> Result<View, JsValue> {
        let Some(of_kind) = Kind::from_name(kind) else {
            return Err(js_error("unknown_view", &format!("no view `{kind}`")));
        };
        let mounted =
            with_page(|page| page.mount(self.id, canvas, of_kind)).ok_or_else(destroyed)?;
        let id = mounted.map_err(|error| js_error("mount", &error))?;
        Ok(View {
            player: self.id,
            id,
            kind: kind.to_owned(),
        })
    }

    pub fn play(&self) -> Result<(), JsValue> {
        self.command("playback_play", json!({}))
    }

    pub fn pause(&self) -> Result<(), JsValue> {
        self.command("playback_pause", json!({}))
    }

    /// Kept within the flight
    pub fn seek(&self, t: f64) -> Result<(), JsValue> {
        self.command("playback_seek", json!({ "t": t }))
    }

    #[wasm_bindgen(getter)]
    pub fn time(&self) -> f64 {
        self.with(|slot| slot.player.session.playhead())
            .unwrap_or(0.0)
    }

    #[wasm_bindgen(getter)]
    pub fn playing(&self) -> bool {
        self.with(|slot| slot.player.session.is_playing())
            .unwrap_or(false)
    }

    /// "dark", "light" or "system"
    #[wasm_bindgen(js_name = setTheme)]
    pub fn set_theme(&self, theme: JsValue) -> Result<(), JsValue> {
        let theme: Choice = serde_wasm_bindgen::from_value(theme)
            .map_err(|error| js_error("options", &error.to_string()))?;
        self.with(|slot| {
            slot.player.set_theme(theme);
            slot.all_due();
        })
    }

    /// "metric", "kmh" or "imperial"
    #[wasm_bindgen(js_name = setUnits)]
    pub fn set_units(&self, units: JsValue) -> Result<(), JsValue> {
        let units: Units = serde_wasm_bindgen::from_value(units)
            .map_err(|error| js_error("options", &error.to_string()))?;
        self.with(|slot| {
            slot.player.set_units(units);
            slot.all_due();
        })
    }

    /// What hears the player's events, called with their type and value: one at a time
    #[wasm_bindgen(js_name = onEvent)]
    pub fn on_event(&self, listener: Option<js_sys::Function>) -> Result<(), JsValue> {
        self.with(|slot| slot.listener = listener)
    }

    /// Leaves every canvas, and frees the flight
    pub fn destroy(&self) {
        with_page(|page| page.slots.retain(|slot| slot.id != self.id));
    }
}

/// A view in a canvas
#[wasm_bindgen]
pub struct View {
    player: u32,
    id: u32,
    kind: String,
}

#[wasm_bindgen]
impl View {
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }

    /// Leaves the canvas to the page
    pub fn unmount(&self) {
        with_page(|page| page.unmount(self.player, self.id));
    }
}
