//! What an aircraft or a battery is called, for all its flights.

use dronerefly_flight_display::details::shown_serial;
use dronerefly_library::{Equipment, EquipmentKind};

pub fn find<'a>(all: &'a [Equipment], kind: EquipmentKind, serial: &str) -> Option<&'a Equipment> {
    all.iter()
        .find(|one| one.kind == kind && one.serial == serial)
}

/// Its name, else its model, else its serial. Two of one model are told apart by the end of
/// their serial, unless serials are hidden.
pub fn called(
    all: &[Equipment],
    kind: EquipmentKind,
    serial: Option<&str>,
    model: Option<&str>,
    hidden: bool,
) -> Option<String> {
    let one = serial.and_then(|serial| find(all, kind, serial));
    if let Some(name) = one.and_then(|one| one.name.clone()) {
        return Some(name);
    }
    let Some(model) = model.or_else(|| one?.model.as_deref()) else {
        return shown_serial(serial, hidden);
    };
    let same = |other: &&Equipment| {
        other.kind == kind && other.name.is_none() && other.model.as_deref() == Some(model)
    };
    match serial {
        Some(serial) if !hidden && all.iter().filter(same).count() > 1 => {
            let count = serial.chars().count();
            let end: String = serial.chars().skip(count.saturating_sub(4)).collect();
            Some(format!("{model} …{end}"))
        }
        _ => Some(model.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_of_one_model_are_told_apart_until_named() {
        let one = |serial: &str, name: Option<&str>| Equipment {
            kind: EquipmentKind::Aircraft,
            serial: serial.to_owned(),
            name: name.map(str::to_owned),
            model: Some("Mini 2".to_owned()),
            flights: 1,
        };
        let name = |all: &[Equipment], hidden| {
            let (kind, serial) = (EquipmentKind::Aircraft, Some("ABCD1234"));
            called(all, kind, serial, Some("Mini 2"), hidden).unwrap()
        };
        let mut all = vec![one("ABCD1234", None)];
        assert_eq!(name(&all, false), "Mini 2");
        all.push(one("ABCD5678", None));
        assert_eq!(name(&all, false), "Mini 2 …1234");
        assert_eq!(name(&all, true), "Mini 2");
        all[0].name = Some("Old one".to_owned());
        assert_eq!(name(&all, true), "Old one");
        // No log tells the model of a battery
        let battery = |hidden| called(&[], EquipmentKind::Battery, Some("ABCD12345"), None, hidden);
        assert_eq!(battery(false).unwrap(), "ABCD12345");
        assert_ne!(battery(true).unwrap(), "ABCD12345");
    }
}
