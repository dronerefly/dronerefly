//! A library that tells it has and can less than it does, as those of some services: to see what the
//! app makes of it, in the tests and with `VIEWER_LIBRARY_HAS` and `VIEWER_LIBRARY_CAN`

use dronerefly_flight_log::Source;
use dronerefly_library::{
    Added, Edit, Equipment, EquipmentKind, Features, FlightDetail, FlightPage, Form, Library,
    LibraryError, LibraryInfo, MapFlights, MapView, NewFlight, Page, PersonCount, Query, Rights,
    Stats, TagCount,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, LibraryError>> + Send + 'a>>;

pub struct Limited {
    pub of: Arc<dyn Library>,
    pub has: Features,
    pub can: Rights,
}

impl Library for Limited {
    fn info(&self) -> Answer<'_, LibraryInfo> {
        Box::pin(async {
            let info = self.of.info().await?;
            Ok(LibraryInfo {
                has: self.has,
                can: self.can,
                ..info
            })
        })
    }
    fn flights<'a>(&'a self, query: &'a Query, page: &'a Page) -> Answer<'a, FlightPage> {
        self.of.flights(query, page)
    }
    fn detail<'a>(&'a self, id: &'a str) -> Answer<'a, FlightDetail> {
        self.of.detail(id)
    }
    fn content<'a>(&'a self, id: &'a str, form: Form) -> Answer<'a, Source> {
        self.of.content(id, form)
    }
    fn tags(&self) -> Answer<'_, Vec<TagCount>> {
        self.of.tags()
    }
    fn people(&self) -> Answer<'_, Vec<PersonCount>> {
        self.of.people()
    }
    fn stats<'a>(&'a self, query: &'a Query) -> Answer<'a, Stats> {
        self.of.stats(query)
    }
    fn map<'a>(&'a self, query: &'a Query, view: MapView) -> Answer<'a, MapFlights> {
        self.of.map(query, view)
    }
    fn add(&self, flight: NewFlight) -> Answer<'_, Added> {
        self.of.add(flight)
    }
    fn edit<'a>(&'a self, ids: &'a [String], edit: &'a Edit) -> Answer<'a, ()> {
        self.of.edit(ids, edit)
    }
    fn delete<'a>(&'a self, ids: &'a [String]) -> Answer<'a, ()> {
        self.of.delete(ids)
    }
    fn restore<'a>(&'a self, ids: &'a [String]) -> Answer<'a, ()> {
        self.of.restore(ids)
    }
    fn purge<'a>(&'a self, ids: &'a [String]) -> Answer<'a, ()> {
        self.of.purge(ids)
    }
    fn equipment(&self) -> Answer<'_, Vec<Equipment>> {
        self.of.equipment()
    }
    fn name_equipment<'a>(
        &'a self,
        kind: EquipmentKind,
        serial: &'a str,
        name: Option<&'a str>,
    ) -> Answer<'a, ()> {
        self.of.name_equipment(kind, serial, name)
    }
}
