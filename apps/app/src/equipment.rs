//! What an aircraft or a battery is called, for all its flights.

use dronerefly_flight_display::details::shown_serial;
use dronerefly_library::{Equipment, EquipmentKind};

pub fn find<'a>(all: &'a [Equipment], kind: EquipmentKind, serial: &str) -> Option<&'a Equipment> {
    all.iter()
        .find(|one| one.kind == kind && one.serial == serial)
}

/// The name the user gave it, else the one its log has, else its model, else its serial. Two that
/// would be called the same are told apart by the end of their serial, unless serials are hidden.
/// `models` are those of the flights that tell no serial, which are called by them.
pub fn called(
    all: &[Equipment],
    models: &[String],
    kind: EquipmentKind,
    serial: Option<&str>,
    model: Option<&str>,
    hidden: bool,
) -> Option<String> {
    let one = serial.and_then(|serial| find(all, kind, serial));
    if let Some(name) = one.and_then(|one| one.name.clone()) {
        return Some(name);
    }
    let Some(name) = one.and_then(known).or(model) else {
        return shown_serial(serial, hidden);
    };
    let same = |other: &&Equipment| {
        other.kind == kind && other.name.is_none() && known(other) == Some(name)
    };
    let is_model = kind == EquipmentKind::Aircraft && models.iter().any(|model| model == name);
    let count = all.iter().filter(same).count() + usize::from(is_model);
    match serial {
        Some(serial) if !hidden && count > 1 => {
            let count = serial.chars().count();
            let end: String = serial.chars().skip(count.saturating_sub(4)).collect();
            Some(format!("{name} …{end}"))
        }
        _ => Some(name.to_owned()),
    }
}

/// What the logs call it
fn known(one: &Equipment) -> Option<&str> {
    one.log_name.as_deref().or(one.model.as_deref())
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
            log_name: None,
            flights: 1,
        };
        let name = |all: &[Equipment], hidden| {
            let (kind, serial) = (EquipmentKind::Aircraft, Some("ABCD1234"));
            called(all, &[], kind, serial, Some("Mini 2"), hidden).unwrap()
        };
        let mut all = vec![one("ABCD1234", None)];
        assert_eq!(name(&all, false), "Mini 2");
        all.push(one("ABCD5678", None));
        assert_eq!(name(&all, false), "Mini 2 …1234");
        assert_eq!(name(&all, true), "Mini 2");
        all[0].name = Some("Old one".to_owned());
        assert_eq!(name(&all, true), "Old one");
        // No log tells the model of a battery
        let battery = |hidden| {
            called(
                &[],
                &[],
                EquipmentKind::Battery,
                Some("ABCD12345"),
                None,
                hidden,
            )
        };
        assert_eq!(battery(false).unwrap(), "ABCD12345");
        assert_ne!(battery(true).unwrap(), "ABCD12345");
    }

    #[test]
    fn the_name_in_the_log_is_used_until_another_is_given() {
        let one = |serial: &str, log_name: Option<&str>| Equipment {
            kind: EquipmentKind::Aircraft,
            serial: serial.to_owned(),
            name: None,
            model: Some("Mini 2".to_owned()),
            log_name: log_name.map(str::to_owned),
            flights: 1,
        };
        let name = |all: &[Equipment], models: &[String], serial| {
            let (kind, model) = (EquipmentKind::Aircraft, Some("Mini 2"));
            called(all, models, kind, serial, model, false).unwrap()
        };
        let mut all = vec![one("ABCD1234", Some("Kestrel")), one("ABCD5678", None)];
        assert_eq!(name(&all, &[], Some("ABCD1234")), "Kestrel");
        assert_eq!(name(&all, &[], Some("ABCD5678")), "Mini 2");
        // Beside flights that tell only their model
        let models = ["Mini 2".to_owned()];
        assert_eq!(name(&all, &models, Some("ABCD5678")), "Mini 2 …5678");
        assert_eq!(name(&all, &models, None), "Mini 2");
        all[0].name = Some("Red".to_owned());
        assert_eq!(name(&all, &models, Some("ABCD1234")), "Red");
    }
}
