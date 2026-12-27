//! Libraries of flights: the trait [`Library`], the same for one on this computer and one on a
//! server, [`StoredLibrary`], kept in an SQLite database with its logs beside, and
//! [`MemoryLibrary`], which lasts as long as the program.
//!
//! A library tells what it has ([`Features`]) and what its user can do ([`Rights`]): an interface
//! asks these, and never what kind of library it is.

use dronerefly_import::{BoxFuture, Shared, Source};

mod change;
mod error;
mod flight;
mod folder;
mod info;
mod map;
mod memory;
mod query;
mod reading;
mod stats;
#[cfg(not(target_arch = "wasm32"))]
mod stored;
mod text;
pub mod track;
mod typed;
pub mod wire;

#[cfg(all(any(test, feature = "series"), not(target_arch = "wasm32")))]
pub mod series;

pub use change::{Added, Edit, Equipment, EquipmentKind, Fields, NewFlight, TagEdit, Was};
pub use error::LibraryError;
pub use flight::{AircraftRef, BatteryRef, FlightDetail, FlightFile, FlightRow, FlightState, Form};
pub use folder::{FileInfo, Folder, MemoryFolder};
pub use info::{Features, LibraryInfo, Rights};
pub use map::{MapCluster, MapFlight, MapFlights, MapView, MAX_TRACKS};
pub use memory::MemoryLibrary;
pub use query::{Bounds, FlightPage, Page, PersonCount, Query, Sort, TagCount, MAX_PAGE};
pub use reading::Readers;
pub use stats::{EquipmentTotal, MonthTotal, Records, Stats, Total};
#[cfg(not(target_arch = "wasm32"))]
pub use stored::{
    copy_database, database_error, Actor, Check, FilesHeld, FlightPath, Progress, StoredFile,
    StoredLibrary,
};

/// A library of flights. A change is whole or not at all, and can be sent again with the same
/// result.
pub trait Library: Shared {
    fn info(&self) -> BoxFuture<'_, Result<LibraryInfo, LibraryError>>;

    fn flights<'a>(
        &'a self,
        query: &'a Query,
        page: &'a Page,
    ) -> BoxFuture<'a, Result<FlightPage, LibraryError>>;
    /// The panel of a flight
    fn detail<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<FlightDetail, LibraryError>>;
    /// A file of a flight, in a form its row tells
    fn content<'a>(
        &'a self,
        id: &'a str,
        form: Form,
    ) -> BoxFuture<'a, Result<Source, LibraryError>>;
    /// All the tags, with their count of flights: for the filter, and to complete one being typed
    fn tags(&self) -> BoxFuture<'_, Result<Vec<TagCount>, LibraryError>>;
    /// Those who added flights, with their count: for the filter
    fn people(&self) -> BoxFuture<'_, Result<Vec<PersonCount>, LibraryError>>;
    /// The totals of the flights that fit
    fn stats<'a>(&'a self, query: &'a Query) -> BoxFuture<'a, Result<Stats, LibraryError>>;
    /// The flights that fit, on a map
    fn map<'a>(
        &'a self,
        query: &'a Query,
        view: MapView,
    ) -> BoxFuture<'a, Result<MapFlights, LibraryError>>;

    fn add(&self, flight: NewFlight) -> BoxFuture<'_, Result<Added, LibraryError>>;
    fn edit<'a>(
        &'a self,
        ids: &'a [String],
        edit: &'a Edit,
    ) -> BoxFuture<'a, Result<(), LibraryError>>;
    /// To the trash, or for good in a library without one
    fn delete<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<(), LibraryError>>;
    fn restore<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<(), LibraryError>>;
    /// Erases flights of the trash, one after another: those before an error are erased. One
    /// already erased is no error.
    fn purge<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<(), LibraryError>>;

    /// The aircraft and batteries of the flights that tell their serial, and those that have a name
    fn equipment(&self) -> BoxFuture<'_, Result<Vec<Equipment>, LibraryError>>;
    /// None takes the name off
    fn name_equipment<'a>(
        &'a self,
        kind: EquipmentKind,
        serial: &'a str,
        name: Option<&'a str>,
    ) -> BoxFuture<'a, Result<(), LibraryError>>;
}
