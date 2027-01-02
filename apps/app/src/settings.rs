//! What the user sets for the whole app, each read where it is used, and kept from one start to
//! the next.

use std::cell::RefCell;
use std::collections::BTreeMap;

use dronerefly_flight_display::Units;
use dronerefly_flight_display::sticks::StickMode;
use dronerefly_library::Sort;
use dronerefly_model::LogKind;
use nsh_core::platform::Appearance;
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::mapbox::Mapbox;
use crate::profile::{Profiles, Strips};
use crate::slide::WIDTH;
use crate::views::{Arrangements, Own, gather};
use dronerefly_flight_drawing::map::choices::{Display, MapLook};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListWidth(pub u16);

impl Default for ListWidth {
    fn default() -> ListWidth {
        ListWidth(WIDTH)
    }
}

/// What the flights are sorted by, and whether the last comes first
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order(pub (Sort, bool));

impl Default for Order {
    fn default() -> Order {
        Order((Sort::Start, true))
    }
}

/// What the user made of the columns of the frames
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Columns {
    /// Those picked, in their order, by the ids of their channels: for the rows of each stream, and
    /// under no name for the rows of any rate
    pub picked: BTreeMap<String, Vec<String>>,
    /// Those made wider or narrower, in points
    pub widths: BTreeMap<String, u16>,
}

const NAME: &str = "settings";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Dark,
    #[default]
    System,
}

/// The room of the timeline, the same for every flight
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeline {
    /// Only a bar to seek in
    pub short: bool,
    /// When it isn't, in points
    pub height: u16,
}

impl Default for Timeline {
    fn default() -> Timeline {
        Timeline {
            short: false,
            height: 92,
        }
    }
}

/// What the overview shows of all the flights
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Overview {
    /// Where they are, rather than what they add up to
    pub map: bool,
    /// On a drawn map, rather than on imagery
    pub drawn: bool,
    /// The months by their count of flights, rather than by their hours
    pub by_flights: bool,
}

/// As they are kept
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    theme: Theme,
    units: Units,
    sticks: StickMode,
    /// Only the ends of the serial numbers show
    hide_serials: bool,
    map: MapLook,
    mapbox: Mapbox,
    displays: BTreeMap<String, Display>,
    #[serde(deserialize_with = "read_or_none")]
    views: Arrangements,
    #[serde(deserialize_with = "read_or_none")]
    own_views: Vec<Own>,
    #[serde(deserialize_with = "read_or_none")]
    profiles: Profiles,
    strips: Strips,
    timeline: Timeline,
    list_width: ListWidth,
    #[serde(deserialize_with = "read_or_none")]
    order: Order,
    #[serde(deserialize_with = "read_or_none")]
    columns: BTreeMap<LogKind, Columns>,
    no_images: bool,
    silent: bool,
    quiet: bool,
    no_updates: bool,
    overview: Overview,
}

/// What is kept, or none when it can't be read: the other settings are still good
fn read_or_none<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    from: D,
) -> Result<T, D::Error> {
    let kept = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(kept).unwrap_or_default())
}

/// Each setting, as a signal of its own: what reads one isn't made again for the others
#[derive(Clone, Copy)]
pub struct Settings {
    pub theme: Signal<Theme>,
    pub units: Signal<Units>,
    pub sticks: Signal<StickMode>,
    /// Only the ends of the serial numbers show
    pub hide_serials: Signal<bool>,
    pub map: Signal<MapLook>,
    pub mapbox: Signal<Mapbox>,
    /// What the map of each view shows, once it was changed
    pub displays: Signal<BTreeMap<String, Display>>,
    /// What the user made of the views ready
    pub views: Signal<Arrangements>,
    /// The user's own views, of every flight
    pub own_views: Signal<Vec<Own>>,
    /// The graph of the timeline
    pub profiles: Signal<Profiles>,
    /// The state over it
    pub strips: Signal<Strips>,
    pub timeline: Signal<Timeline>,
    /// How wide the list is, in points
    pub list_width: Signal<ListWidth>,
    /// The sort of the list
    pub order: Signal<Order>,
    /// The columns of the frames, for each kind of flight
    pub columns: Signal<BTreeMap<LogKind, Columns>>,
    /// The images of the logs are left out of the files exported
    pub no_images: Signal<bool>,
    /// The app makes no sound
    pub silent: Signal<bool>,
    /// The app doesn't tell what went well
    pub quiet: Signal<bool>,
    /// The app doesn't look for a newer version as it starts
    pub no_updates: Signal<bool>,
    pub overview: Signal<Overview>,
}

impl Default for Settings {
    /// Those kept
    fn default() -> Settings {
        let kept = Kept::read();
        Settings {
            theme: signal(kept.theme),
            units: signal(kept.units),
            sticks: signal(kept.sticks),
            hide_serials: signal(kept.hide_serials),
            map: signal(kept.map),
            mapbox: signal(kept.mapbox),
            displays: signal(kept.displays),
            views: signal(kept.views),
            own_views: signal(kept.own_views),
            profiles: signal(kept.profiles),
            strips: signal(kept.strips),
            timeline: signal(kept.timeline),
            list_width: signal(kept.list_width),
            order: signal(kept.order),
            columns: signal(kept.columns),
            no_images: signal(kept.no_images),
            silent: signal(kept.silent),
            quiet: signal(kept.quiet),
            no_updates: signal(kept.no_updates),
            overview: signal(kept.overview),
        }
    }
}

impl Kept {
    fn read() -> Kept {
        let read = |json: String| serde_json::from_str(&json).ok();
        let mut kept: Kept = Storage::get_item(NAME).and_then(read).unwrap_or_default();
        kept.own_views.extend(gather(&mut kept.views));
        kept
    }
}

impl Settings {
    fn take(self, kept: Kept) {
        batch(|| {
            self.theme.set(kept.theme);
            self.units.set(kept.units);
            self.sticks.set(kept.sticks);
            self.hide_serials.set(kept.hide_serials);
            self.map.set(kept.map);
            self.mapbox.set(kept.mapbox);
            self.displays.set(kept.displays);
            self.views.set(kept.views);
            self.own_views.set(kept.own_views);
            self.profiles.set(kept.profiles);
            self.strips.set(kept.strips);
            self.timeline.set(kept.timeline);
            self.list_width.set(kept.list_width);
            self.order.set(kept.order);
            self.columns.set(kept.columns);
            self.no_images.set(kept.no_images);
            self.silent.set(kept.silent);
            self.quiet.set(kept.quiet);
            self.no_updates.set(kept.no_updates);
            self.overview.set(kept.overview);
        });
    }
}

pub fn settings() -> Settings {
    untracked(|| global::<Settings>().get())
}

pub fn units() -> Units {
    settings().units.get()
}

pub fn hides_serials() -> bool {
    settings().hide_serials.get()
}

/// Applies the settings, and keeps each change from now on
pub fn keep() {
    let Settings {
        theme,
        units,
        sticks,
        hide_serials,
        map,
        mapbox,
        displays,
        views,
        own_views,
        profiles,
        strips,
        timeline,
        list_width,
        order,
        columns,
        no_images,
        silent,
        quiet,
        no_updates,
        overview,
    } = settings();
    effect(move || {
        set_color_scheme(match theme.get() {
            Theme::Light => Appearance::Light,
            Theme::Dark => Appearance::Dark,
            Theme::System => Appearance::System,
        });
    });
    let kept = RefCell::new(Kept::read());
    effect(move || {
        let now = Kept {
            theme: theme.get(),
            units: units.get(),
            sticks: sticks.get(),
            hide_serials: hide_serials.get(),
            map: map.get(),
            mapbox: mapbox.get(),
            displays: displays.get(),
            views: views.get(),
            own_views: own_views.get(),
            profiles: profiles.get(),
            strips: strips.get(),
            timeline: timeline.get(),
            list_width: list_width.get(),
            order: order.get(),
            columns: columns.get(),
            no_images: no_images.get(),
            silent: silent.get(),
            quiet: quiet.get(),
            no_updates: no_updates.get(),
            overview: overview.get(),
        };
        let is_new = *kept.borrow() != now;
        if is_new {
            let json = serde_json::to_string(&now).expect("settings are plain values");
            // Without room for it, a setting lasts as long as the app
            let _ = Storage::set_item(NAME, json);
            kept.replace(now);
        }
    });
    // Another tab of the browser would lose what this one sets, and this one what it sets
    Storage::on_change(|change| {
        if change.key() == Some(NAME) {
            settings().take(Kept::read());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_that_is_missing_takes_its_default() {
        let kept: Kept =
            serde_json::from_str(r#"{"units":"ft-kmh","map":{"globe":false}}"#).unwrap();
        assert_eq!(kept.units.name(), "ft-kmh");
        assert!(!kept.map.globe && kept.map.shadows && !kept.hide_serials && !kept.no_images);
        let json = serde_json::to_string(&kept).unwrap();
        assert!(serde_json::from_str::<Kept>(&json).unwrap() == kept);
        // Nor do views that can't be read take the rest with them
        let kept: Kept =
            serde_json::from_str(r#"{"units":"ft-kmh","views":{"balloon":3}}"#).unwrap();
        assert!(kept.units.name() == "ft-kmh" && kept.views.is_empty());
    }
}
