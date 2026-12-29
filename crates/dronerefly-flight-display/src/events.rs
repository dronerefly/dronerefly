//! What the events of a flight say.

use dronerefly_model::{Event, EventKind};

use crate::units::Units;

/// The name of an event without its own message
fn kind_label(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Message => "Message",
        EventKind::Photo => "Photo",
        EventKind::Snapshot => "Snapshot",
        EventKind::VideoStart => "Video started",
        EventKind::VideoStop => "Video stopped",
        EventKind::Takeoff => "Takeoff",
        EventKind::Landing => "Landing",
        EventKind::LowBattery => "Low battery",
        EventKind::CriticalBattery => "Critical battery",
        EventKind::AutomaticAction => "Automatic action",
        EventKind::FlightMode => "Flight mode",
        EventKind::ReturnHome => "Return home",
        EventKind::HomePoint => "Home point",
        EventKind::Setting => "Setting",
        EventKind::BatteryLevel => "Battery level",
        EventKind::Farthest => "Farthest point",
        EventKind::GnssUnused => "GPS not used",
        EventKind::SignalLost => "Signal lost",
        EventKind::Unknown => "Event",
    }
}

/// What an event says, its value in the user's units, or else the name of its kind
pub fn text(event: &Event, units: Units) -> String {
    event
        .text(|quantity, value| {
            let shown = units.convert(quantity, value);
            format!("{shown:.0} {}", units.unit(quantity))
        })
        .unwrap_or_else(|| match (event.kind, event.count) {
            (EventKind::Photo, count @ 2..) => format!("Series of {count} photos"),
            (kind, _) => kind_label(kind).to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use dronerefly_model::Severity;

    use super::*;

    #[test]
    fn a_series_of_photos_tells_how_many() {
        let photos = |count: u32| Event {
            t: 0.0,
            kind: EventKind::Photo,
            severity: Severity::Info,
            message: None,
            value: None,
            count,
            origin: dronerefly_model::EventOrigin::Recorded,
        };
        assert_eq!(text(&photos(1), Units::default()), "Photo");
        assert_eq!(text(&photos(5), Units::default()), "Series of 5 photos");
    }
}
