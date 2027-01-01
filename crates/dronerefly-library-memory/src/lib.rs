//! A library that lasts as long as the program: a list of flights, with their logs. It does what
//! one on a disk does, but for the trash: the series of tests is the same for both.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dronerefly_flight_log::Keychains;
use dronerefly_import::{BoxFuture, Source};
use jiff::Timestamp;

use dronerefly_library::making::{
    self, file_name, fold, form_of, stem, Detail, Hashes, Placed, Reading, Start,
};
use dronerefly_library::{
    Added, Edit, Equipment, EquipmentKind, Features, FlightDetail, FlightFile, FlightPage,
    FlightRow, FlightState, Form, Library, LibraryError, LibraryInfo, MapFlight, MapFlights,
    MapView, NewFlight, Page, PersonCount, Query, Readers, Rights, Stats, TagCount,
};

mod list;
mod stats;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

type Result<T, E = LibraryError> = std::result::Result<T, E>;

/// Milliseconds between the starts of two logs of one flight
const APART: i64 = 2000;

/// A library in memory. Its clones are the same library.
#[derive(Clone)]
pub struct MemoryLibrary {
    held: Arc<Mutex<Held>>,
    readers: Readers,
    limits: Option<Limits>,
    /// The user can write names, tags and notes
    edits: bool,
}

/// The most it holds: one flight more is [`LibraryError::Full`], before anything is read of it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub flights: usize,
    /// Of their files, all together
    pub bytes: u64,
}

/// Flights taken off a library, with all there is of them, for as long as they may be put back
#[derive(Clone, Default)]
pub struct Taken(Arc<Mutex<Vec<HeldFlight>>>);

struct Held {
    name: String,
    revision: u64,
    /// Of the next flight
    key: u64,
    /// In the order of their keys, as they were added
    flights: Vec<HeldFlight>,
    names: Names,
}

/// The names of the equipment, by serial, and as they are searched
type Names = BTreeMap<(EquipmentKind, String), (String, String)>;

/// A flight, with its files
struct HeldFlight {
    key: u64,
    /// What is told of it, but for what depends on the others
    row: FlightRow,
    detail: Detail,
    /// Its log first
    files: Vec<(Form, Source)>,
    keychains: Option<Keychains>,
    /// Written by the user, where the log tells none
    start: Option<Start>,
    /// Name, notes, tags, place and model, as they are searched
    text: String,
    /// Another log of the same flight, shown instead
    same_as: Option<u64>,
}

impl MemoryLibrary {
    pub fn new(name: &str, readers: Readers) -> MemoryLibrary {
        MemoryLibrary {
            held: Arc::new(Mutex::new(Held {
                name: name.to_owned(),
                revision: 0,
                key: 0,
                flights: Vec::new(),
                names: Names::new(),
            })),
            readers,
            limits: None,
            edits: true,
        }
    }

    /// Nothing can be written of its flights: it would be lost with them
    pub fn without_edits(mut self) -> MemoryLibrary {
        self.edits = false;
        self
    }

    pub fn with_limits(mut self, limits: Limits) -> MemoryLibrary {
        self.limits = Some(limits);
        self
    }

    /// The keychains that came with the log of a flight or were fetched for it, to open it without
    /// asking for them again
    pub fn keychains(&self, id: &str) -> Result<Option<Keychains>> {
        let held = self.held();
        Ok(held.flights[held.position(id)?].keychains.clone())
    }

    /// Bytes of the files
    pub fn size(&self) -> u64 {
        self.held().size()
    }

    /// Whether a file can join it, asked before the file is read: one it has already can
    pub fn check_room(&self, bytes: &[u8]) -> Result<()> {
        let Some(most) = self.limits else {
            return Ok(());
        };
        let held = self.held();
        match held.is_over(most, bytes) && held.position(Hashes::of(bytes).id()).is_err() {
            true => Err(LibraryError::Full),
            false => Ok(()),
        }
    }

    /// Takes flights off, kept in `taken` until it is dropped
    pub fn take(&self, ids: &[String], taken: &Taken) -> Result<()> {
        let gone = self.held().take(ids)?;
        *taken.0.lock().unwrap_or_else(PoisonError::into_inner) = gone;
        Ok(())
    }

    /// Puts back what was taken off, as it was. One added again meanwhile stays as it is.
    pub fn put_back(&self, taken: &Taken) -> Result<()> {
        let mut taken = taken.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut held = self.held();
        taken.retain(|flight| held.position(&flight.row.id).is_err());
        if let Some(most) = self.limits {
            let size: u64 = taken.iter().map(HeldFlight::size).sum();
            let count = held.flights.len() + taken.len();
            if count > most.flights || held.size() + size > most.bytes {
                return Err(LibraryError::Full);
            }
        }
        held.put_back(std::mem::take(&mut *taken));
        Ok(())
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a flight whose file was read elsewhere, as in a worker of the browser
    pub async fn add_read(&self, new: NewFlight, reading: Reading) -> Result<Added> {
        self.add_flight(new, Some(reading)).await
    }

    async fn add_flight(&self, new: NewFlight, mut reading: Option<Reading>) -> Result<Added> {
        let color = new.color.as_deref().map(making::color).transpose()?;
        let hashes = match &reading {
            Some(reading) => Hashes::of_read(&new.file.bytes, reading),
            None => Hashes::of(&new.file.bytes),
        };
        let form = form_of(&new.file.bytes);
        loop {
            {
                let mut held = self.held();
                let known = held.position(hashes.id()).ok();
                let has_read = known.is_some_and(|at| held.flights[at].has_read(form));
                match (known, reading.take()) {
                    // A file that would teach nothing
                    (Some(at), _) if has_read => {
                        return Ok(Added::AlreadyThere(held.flights[at].row.clone()));
                    }
                    (Some(at), Some(reading)) => {
                        return Ok(held.complete(at, new.file, reading));
                    }
                    (None, _)
                        if self
                            .limits
                            .is_some_and(|most| held.is_over(most, &new.file.bytes)) =>
                    {
                        return Err(LibraryError::Full);
                    }
                    (None, Some(reading)) => {
                        let row = held.insert(new, color.flatten(), &hashes, reading);
                        return Ok(Added::New(row));
                    }
                    (_, None) => {}
                }
            }
            // Not while the library is held: it is the long part, and others may add meanwhile
            let (name, bytes) = (&new.file.name, new.file.bytes.clone());
            let read = Reading::of(name, bytes, new.keychains.clone(), &self.readers);
            reading = Some(read.await?);
        }
    }
}

impl Held {
    fn size(&self) -> u64 {
        self.flights.iter().map(HeldFlight::size).sum()
    }

    /// Whether it would be with this one
    fn is_over(&self, most: Limits, bytes: &[u8]) -> bool {
        let size = self.size() + bytes.len() as u64;
        self.flights.len() >= most.flights || size > most.bytes
    }

    fn position(&self, id: &str) -> Result<usize> {
        let at = self.flights.iter().position(|flight| flight.row.id == id);
        at.ok_or_else(|| LibraryError::NotFound(id.to_owned()))
    }

    /// Flights, each once: all must be there
    fn positions(&self, ids: &[String]) -> Result<BTreeSet<usize>> {
        ids.iter().map(|id| self.position(id)).collect()
    }

    /// Those that are shown: one for each flight
    fn shown(&self) -> impl Iterator<Item = &HeldFlight> {
        let shown = |flight: &&HeldFlight| flight.same_as.is_none();
        self.flights.iter().filter(shown)
    }

    fn insert(
        &mut self,
        new: NewFlight,
        color: Option<String>,
        hashes: &Hashes,
        reading: Reading,
    ) -> FlightRow {
        let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
        self.key += 1;
        let mut flight = HeldFlight {
            key: self.key,
            row: FlightRow {
                id: hashes.id().to_owned(),
                sha256: hashes.log.clone(),
                name: filled(new.name.map(|name| name.trim().to_owned())),
                notes: filled(new.notes),
                color,
                tags: in_order(making::tags(&new.tags)),
                added_at: Timestamp::from_millisecond(Timestamp::now().as_millisecond()).ok(),
                own: true,
                ..FlightRow::default()
            },
            detail: Detail::default(),
            files: Vec::new(),
            keychains: None,
            start: None,
            text: String::new(),
            same_as: None,
        };
        flight.keep(new.file, reading.form);
        self.flights.push(flight);
        let at = self.flights.len() - 1;
        self.write(at, reading);
        self.revision += 1;
        self.flights[at].row.clone()
    }

    /// Another file of a flight, or the same one that can be read now
    fn complete(&mut self, at: usize, file: Source, reading: Reading) -> Added {
        let form = reading.form;
        let flight = &mut self.flights[at];
        let was_ready = flight.row.state == FlightState::Ready;
        // A file that teaches nothing isn't kept beside one that was read
        if reading.is_ready() || !was_ready {
            if !flight.files.iter().any(|(there, _)| *there == form) {
                flight.keep(file, form);
            }
            // The log tells the most: a flight file read before it gives it its place
            if !was_ready || form == Form::Log {
                self.write(at, reading);
            }
            self.revision += 1;
        }
        Added::AlreadyThere(self.flights[at].row.clone())
    }

    /// Puts what was read of a flight in place of what was read before
    fn write(&mut self, at: usize, reading: Reading) {
        let before = self.flights[at].moment();
        let flight = &mut self.flights[at];
        let old = std::mem::take(&mut flight.row);
        flight.row = FlightRow {
            id: old.id,
            sha256: old.sha256,
            name: old.name,
            notes: old.notes,
            color: old.color,
            tags: old.tags,
            added_at: old.added_at,
            own: old.own,
            files: old.files,
            ..reading.row()
        };
        flight.same_as = None;
        flight.keychains = reading.keychains.or(flight.keychains.take());
        flight.detail = reading.detail;
        flight.write_start();
        flight.write_text();
        self.choose(before);
        self.choose(self.flights[at].moment());
    }

    /// Chooses the log shown among those of one flight, as the phone's and the aircraft's. One with
    /// something the user wrote is always shown, so that nothing written is ever hidden; else the
    /// longest is.
    fn choose(&mut self, moment: Option<Moment>) {
        let Some((serial, start)) = moment else {
            return;
        };
        let near = |flight: &&mut HeldFlight| {
            let at = flight.moment();
            at.is_some_and(|(its, at)| its == serial && (at - start).abs() <= APART)
        };
        let mut logs: Vec<&mut HeldFlight> = self.flights.iter_mut().filter(near).collect();
        let longer = |a: &HeldFlight, b: &HeldFlight| {
            let duration = |flight: &HeldFlight| flight.row.duration.unwrap_or(f64::NEG_INFINITY);
            duration(b).total_cmp(&duration(a))
        };
        // Those as long stay in the order of their keys
        logs.sort_by(|a, b| (b.is_written().cmp(&a.is_written())).then_with(|| longer(a, b)));
        let shown = logs.first().map(|flight| flight.key);
        for flight in logs {
            let hidden = Some(flight.key) != shown && !flight.is_written();
            flight.same_as = shown.filter(|_| hidden);
        }
    }

    fn edit(&mut self, ids: &[String], edit: &Edit) -> Result<()> {
        let color = edit.set.color.as_deref().map(making::color).transpose()?;
        let start = edit.set.start.as_deref().map(making::start).transpose()?;
        let add = making::tags(&edit.tags.add);
        let remove = making::tags(&edit.tags.remove);
        let flights = self.positions(ids)?;
        // All that may refuse it comes before the first change
        if let Some(was) = &edit.was {
            for at in &flights {
                let notes = self.flights[*at].row.notes.clone().unwrap_or_default();
                // Those of the change itself: it was sent twice
                if notes != was.notes && edit.set.notes.as_ref() != Some(&notes) {
                    return Err(LibraryError::Conflict { notes });
                }
            }
        }
        for at in flights {
            let before = self.flights[at].moment();
            let flight = &mut self.flights[at];
            let row = &mut flight.row;
            let filled = |text: &str| Some(text.to_owned()).filter(|text| !text.is_empty());
            if let Some(name) = &edit.set.name {
                row.name = filled(name.trim());
            }
            if let Some(notes) = &edit.set.notes {
                row.notes = filled(notes);
            }
            if let Some(color) = &color {
                row.color.clone_from(color);
            }
            row.tags.retain(|tag| !remove.contains(tag));
            let new = add.iter().filter(|tag| !row.tags.contains(tag)).cloned();
            let new: Vec<String> = new.collect();
            row.tags.extend(new);
            row.tags = in_order(std::mem::take(&mut row.tags));
            // What a log tells is left as it is
            if let Some(start) = start.filter(|_| flight.detail.summary.start.is_none()) {
                flight.start = start;
                flight.same_as = None;
                flight.row.start = None;
                flight.row.utc_offset = flight.detail.meta.utc_offset;
                flight.write_start();
            }
            flight.write_text();
            self.choose(before);
            self.choose(self.flights[at].moment());
        }
        self.revision += 1;
        Ok(())
    }

    fn take(&mut self, ids: &[String]) -> Result<Vec<HeldFlight>> {
        let mut taken = Vec::new();
        // The last first: those before it stay where they are
        for at in self.positions(ids)?.into_iter().rev() {
            let gone = self.flights.remove(at);
            for flight in &mut self.flights {
                flight.same_as = flight.same_as.filter(|shown| *shown != gone.key);
            }
            self.choose(gone.moment());
            taken.push(gone);
        }
        self.revision += 1;
        Ok(taken)
    }

    fn put_back(&mut self, flights: Vec<HeldFlight>) {
        for mut flight in flights {
            flight.same_as = None;
            let moment = flight.moment();
            let at = self.flights.partition_point(|one| one.key < flight.key);
            self.flights.insert(at, flight);
            self.choose(moment);
        }
        self.revision += 1;
    }

    fn tags(&self) -> Vec<TagCount> {
        let mut counts = BTreeMap::new();
        for tag in self.shown().flat_map(|flight| &flight.row.tags) {
            *counts.entry((fold(tag), tag)).or_default() += 1;
        }
        let counts = counts.into_iter().map(|((_, tag), flights)| TagCount {
            tag: tag.clone(),
            flights,
        });
        counts.collect()
    }

    fn equipment(&self) -> Vec<Equipment> {
        let mut all: BTreeMap<(EquipmentKind, &str), Equipment> = BTreeMap::new();
        fn one<'a, 'b>(
            all: &'b mut BTreeMap<(EquipmentKind, &'a str), Equipment>,
            kind: EquipmentKind,
            serial: &'a str,
        ) -> &'b mut Equipment {
            all.entry((kind, serial)).or_insert_with(|| Equipment {
                kind,
                serial: serial.to_owned(),
                name: None,
                model: None,
                log_name: None,
                flights: 0,
            })
        }
        let mut flights: Vec<&HeldFlight> = self.shown().collect();
        // The model and the name are those its last flight tells
        flights.sort_by_key(|flight| flight.row.start);
        for HeldFlight { row, detail, .. } in flights {
            if let Some(serial) = &row.aircraft.serial {
                let aircraft = one(&mut all, EquipmentKind::Aircraft, serial);
                aircraft.flights += 1;
                aircraft.model.clone_from(&row.aircraft.model);
                aircraft.log_name = detail.meta.aircraft.given_name().map(str::to_owned);
            }
            for serial in serials(row) {
                one(&mut all, EquipmentKind::Battery, serial).flights += 1;
            }
        }
        for ((kind, serial), (name, _)) in &self.names {
            one(&mut all, *kind, serial).name = Some(name.clone());
        }
        all.into_values().collect()
    }

    fn name_one(&mut self, kind: EquipmentKind, serial: &str, name: Option<&str>) {
        let key = (kind, serial.to_owned());
        match name.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => self.names.insert(key, (name.to_owned(), fold(name))),
            None => self.names.remove(&key),
        };
        self.revision += 1;
    }

    fn map(&self, query: &Query, view: MapView) -> Result<MapFlights> {
        let flights = self.fitting(query);
        let takeoffs = flights.iter().map(|flight| flight.row.takeoff);
        Placed::of(takeoffs, view).shown(
            |at| Ok(flights[at].row.id.clone()),
            |at, takeoff| {
                let row = &flights[at].row;
                Ok(MapFlight {
                    id: row.id.clone(),
                    takeoff,
                    track: row.track.clone(),
                    color: row.color.clone(),
                })
            },
        )
    }
}

/// The aircraft and the start in milliseconds: what tells the logs that may be of one flight
type Moment = (String, i64);

impl HeldFlight {
    /// Bytes of its files
    fn size(&self) -> u64 {
        let files = self.files.iter();
        files.map(|(_, file)| file.bytes.len() as u64).sum()
    }

    fn has_read(&self, form: Form) -> bool {
        let there = self.files.iter().any(|(there, _)| *there == form);
        there && self.row.state == FlightState::Ready
    }

    fn keep(&mut self, file: Source, form: Form) {
        let name = file_name(&file.name);
        self.files.push((form, Source { name, ..file }));
        self.files.sort_by_key(|(form, _)| *form == Form::Refly);
        let files = self.files.iter().map(|(form, file)| FlightFile {
            form: *form,
            name: Some(file.name.clone()),
            size: Some(file.bytes.len() as u64),
            url: None,
        });
        self.row.files = files.collect();
        self.write_text();
    }

    /// None when the log doesn't tell both: nothing is concluded
    fn moment(&self) -> Option<Moment> {
        let serial = self.row.aircraft.serial.clone()?;
        Some((serial, self.row.start?.as_millisecond()))
    }

    /// Whether the user wrote something of it
    fn is_written(&self) -> bool {
        let row = &self.row;
        row.name.is_some()
            || row.notes.is_some()
            || row.color.is_some()
            || self.start.is_some()
            || !row.tags.is_empty()
    }

    /// Puts the start that the user wrote where the log told none
    fn write_start(&mut self) {
        let own = self.start.filter(|_| self.row.start.is_none());
        self.row.own_start = own.is_some();
        if let Some((at, offset)) = own {
            self.row.start = Timestamp::from_millisecond(at).ok();
            self.row.utc_offset = Some(offset);
        }
    }

    /// Writes again what is searched of it, after any change
    fn write_text(&mut self) {
        let row = &self.row;
        let aircraft = &self.detail.meta.aircraft.name;
        let texts = [
            &row.name,
            &row.notes,
            &row.place,
            &row.aircraft.model,
            aircraft,
        ];
        let texts = texts.into_iter().flatten().chain(&row.tags);
        let files = self.files.iter().filter_map(|(_, file)| stem(&file.name));
        let texts: Vec<&str> = texts.map(String::as_str).chain(files).collect();
        self.text = fold(&texts.join("\n"));
    }
}

/// The serials of the batteries of a flight, each once
fn serials(row: &FlightRow) -> BTreeSet<&str> {
    let serials = row.batteries.iter().filter_map(|b| b.serial.as_deref());
    serials.collect()
}

/// Tags as they are shown
fn in_order(mut tags: Vec<String>) -> Vec<String> {
    tags.sort_by_cached_key(|tag| (fold(tag), tag.clone()));
    tags
}

impl Library for MemoryLibrary {
    fn info(&self) -> BoxFuture<'_, Result<LibraryInfo>> {
        Box::pin(async {
            let held = self.held();
            Ok(LibraryInfo {
                id: "memory".to_owned(),
                name: held.name.clone(),
                count: Some(held.shown().count() as u64),
                revision: Some(held.revision),
                has: Features {
                    names: self.edits,
                    notes: self.edits,
                    tags: self.edits,
                    colors: self.edits,
                    dates: self.edits,
                    equipment: true,
                    people: false,
                    maintenance: false,
                    trash: false,
                    details: true,
                    search: true,
                    stats: true,
                    map: true,
                },
                can: Rights {
                    edit: self.edits,
                    edit_own: self.edits,
                    purge: false,
                    ..Rights::ALL
                },
            })
        })
    }

    fn flights<'a>(
        &'a self,
        query: &'a Query,
        page: &'a Page,
    ) -> BoxFuture<'a, Result<FlightPage>> {
        Box::pin(async { self.held().page(query, page) })
    }

    fn detail<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<FlightDetail>> {
        Box::pin(async {
            let held = self.held();
            let flight = &held.flights[held.position(id)?];
            Ok(FlightDetail {
                row: flight.row.clone(),
                meta: flight.detail.meta.clone(),
                summary: flight.detail.summary.clone(),
            })
        })
    }

    fn content<'a>(&'a self, id: &'a str, form: Form) -> BoxFuture<'a, Result<Source>> {
        Box::pin(async move {
            let held = self.held();
            let files = &held.flights[held.position(id)?].files;
            let file = files.iter().find(|(there, _)| *there == form);
            let (_, file) = file.ok_or(LibraryError::Unsupported)?;
            Ok(file.clone())
        })
    }

    fn tags(&self) -> BoxFuture<'_, Result<Vec<TagCount>>> {
        Box::pin(async { Ok(self.held().tags()) })
    }

    fn people(&self) -> BoxFuture<'_, Result<Vec<PersonCount>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn stats<'a>(&'a self, query: &'a Query) -> BoxFuture<'a, Result<Stats>> {
        Box::pin(async { Ok(self.held().stats(query)) })
    }

    fn map<'a>(&'a self, query: &'a Query, view: MapView) -> BoxFuture<'a, Result<MapFlights>> {
        Box::pin(async move { self.held().map(query, view) })
    }

    fn add(&self, flight: NewFlight) -> BoxFuture<'_, Result<Added>> {
        Box::pin(self.add_flight(flight, None))
    }

    fn edit<'a>(&'a self, ids: &'a [String], edit: &'a Edit) -> BoxFuture<'a, Result<()>> {
        Box::pin(async {
            match self.edits {
                true => self.held().edit(ids, edit),
                false => Err(LibraryError::Unsupported),
            }
        })
    }

    fn delete<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { self.held().take(ids).map(drop) })
    }

    fn restore<'a>(&'a self, _: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Err(LibraryError::Unsupported) })
    }

    fn purge<'a>(&'a self, _: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Err(LibraryError::Unsupported) })
    }

    fn equipment(&self) -> BoxFuture<'_, Result<Vec<Equipment>>> {
        Box::pin(async { Ok(self.held().equipment()) })
    }

    fn name_equipment<'a>(
        &'a self,
        kind: EquipmentKind,
        serial: &'a str,
        name: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if !self.edits {
                return Err(LibraryError::Unsupported);
            }
            self.held().name_one(kind, serial, name);
            Ok(())
        })
    }
}
