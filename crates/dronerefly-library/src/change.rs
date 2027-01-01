use dronerefly_flight_log::Keychains;
use dronerefly_import::Source;
use serde::{Deserialize, Serialize};

use crate::FlightRow;

/// A flight to add
#[derive(Debug, Clone)]
pub struct NewFlight {
    /// The log, or a `.refly`
    pub file: Source,
    /// Those already had, of an encrypted log
    pub keychains: Option<Keychains>,
    pub name: Option<String>,
    pub notes: Option<String>,
    pub color: Option<String>,
    pub tags: Vec<String>,
}

impl NewFlight {
    /// A file, and nothing said of its flight
    pub fn new(name: impl Into<String>, bytes: Vec<u8>) -> Self {
        NewFlight {
            file: Source {
                name: name.into(),
                bytes,
            },
            keychains: None,
            name: None,
            notes: None,
            color: None,
            tags: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Added {
    New(FlightRow),
    /// What the user wrote of it was left as it was. It may have gained what it lacked: its
    /// keychains, or its log
    AlreadyThere(FlightRow),
    /// It was in the trash
    Restored(FlightRow),
}

impl Added {
    pub fn row(&self) -> &FlightRow {
        match self {
            Added::New(row) | Added::AlreadyThere(row) | Added::Restored(row) => row,
        }
    }
}

/// A change of one or several flights
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Edit {
    pub set: Fields,
    pub tags: TagEdit,
    /// The notes this change started from: refused with [`crate::LibraryError::Conflict`] if they
    /// aren't any more
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<Was>,
}

/// A field left out doesn't change, an empty one is cleared
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fields {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// "#7dd3fc"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Of a flight whose log tells none, left as it is by the others: when it started, in its
    /// local time, as "2024-04-13T16:03:00+02:00"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TagEdit {
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Was {
    /// Empty for none
    pub notes: String,
}

/// An aircraft or a battery, whose name is for all its flights
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Equipment {
    pub kind: EquipmentKind,
    pub serial: String,
    pub name: Option<String>,
    /// Of an aircraft: the one its last flight tells
    #[serde(default)]
    pub model: Option<String>,
    /// Of an aircraft: the name its owner gave it in the app that flies it, as the log of its last
    /// flight tells it
    #[serde(default)]
    pub log_name: Option<String>,
    /// Those of the trash left out
    #[serde(default)]
    pub flights: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EquipmentKind {
    Aircraft,
    Battery,
}
