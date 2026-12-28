//! The open library as the screens show it: the flights that fit the filters, what is chosen among
//! them, and what is typed of them. It asks nothing itself: [`super::Libraries`] does.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dronerefly_flight_log::Keychains;
use dronerefly_library::{
    track, Bounds, Edit, Equipment, EquipmentKind, FlightRow, Library, LibraryError, LibraryInfo,
    Page, PersonCount, Query, Sort, Stats, TagCount, Was,
};
use dronerefly_library_memory::MemoryLibrary;
#[cfg(not(target_arch = "wasm32"))]
use dronerefly_library_remote::{Away, KeptLibrary};
use dronerefly_model::LogMeta;
use egui::Vec2;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};

use super::calendar::{Calendar, Pick};
use super::map::{Here, Mapped};
#[cfg(not(target_arch = "wasm32"))]
use super::on_disk::OnDisk;
use super::overview::Choices;
use super::LibraryView;

/// The height of a flight in the list, and of the name of a month over its flights
pub const ROW: f32 = 56.0;
pub const MONTH: f32 = 32.0;

/// How many flights are asked at first, and past those in view
pub const AHEAD: usize = 200;

/// A library that is open. Its clones are the same one, which closes with the last.
#[derive(Clone)]
pub struct Handle {
    pub library: Arc<dyn Library>,
    /// Itself, in memory
    pub in_memory: Option<MemoryLibrary>,
    /// Itself, on this computer
    #[cfg(not(target_arch = "wasm32"))]
    pub on_disk: Option<OnDisk>,
    /// Itself, on a server
    #[cfg(not(target_arch = "wasm32"))]
    pub kept: Option<KeptLibrary>,
}

impl Handle {
    /// One known by the trait alone
    pub fn new(library: impl Library + 'static) -> Handle {
        Handle {
            library: Arc::new(library),
            in_memory: None,
            #[cfg(not(target_arch = "wasm32"))]
            on_disk: None,
            #[cfg(not(target_arch = "wasm32"))]
            kept: None,
        }
    }

    pub fn in_memory(library: MemoryLibrary) -> Handle {
        Handle {
            in_memory: Some(library.clone()),
            ..Handle::new(library)
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn on_server(kept: KeptLibrary) -> Handle {
        Handle {
            kept: Some(kept.clone()),
            ..Handle::new(kept)
        }
    }

    pub fn is_on_server(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.kept.is_some();
        #[cfg(target_arch = "wasm32")]
        false
    }

    /// Whether it gives the keychains of its encrypted logs: a server doesn't
    pub fn has_keychains(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.on_disk.is_some() {
            return true;
        }
        self.in_memory.is_some()
    }

    pub fn keychains(&self, id: &str) -> Option<Keychains> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(on_disk) = &self.on_disk {
            return on_disk.keychains(id);
        }
        self.in_memory.as_ref()?.keychains(id).ok()?
    }

    /// Reads again the logs that couldn't be, where they are kept from one launch to the next. How
    /// many could be read.
    pub async fn read_again(&self) -> Result<usize, LibraryError> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(on_disk) = &self.on_disk {
            return on_disk.read_again().await;
        }
        Ok(0)
    }
}

/// A flight of the list, with its small track ready to be drawn
pub struct Row {
    pub flight: FlightRow,
    /// In a square of side 1 around 0, north up
    pub track: Vec<Vec2>,
}

/// What the flight is called: its name, else where it was, else its file
pub fn title(flight: &FlightRow) -> String {
    let file = || {
        let name = flight.files.first()?.name.as_deref()?;
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        (!stem.is_empty()).then(|| stem.to_owned())
    };
    (flight.name.clone())
        .or_else(|| flight.place.clone())
        .or_else(file)
        .unwrap_or_else(|| "Flight".to_owned())
}

impl From<FlightRow> for Row {
    fn from(flight: FlightRow) -> Self {
        let points = flight.track.as_deref().and_then(track::decode);
        Row {
            track: square(&points.unwrap_or_default()),
            flight,
        }
    }
}

impl Row {
    pub fn title(&self) -> String {
        title(&self.flight)
    }

    /// When it started, in its own local time
    pub fn start(&self) -> Option<ZonedDateTime> {
        Some(self.time().local_time(self.flight.start?))
    }

    /// What its times are told in
    pub fn zone(&self) -> String {
        self.time().zone()
    }

    fn time(&self) -> LogMeta {
        LogMeta {
            utc_offset: self.flight.utc_offset,
            ..LogMeta::default()
        }
    }
}

/// Points of latitude and longitude, flat in a square of side 1 around 0, their proportions kept
fn square(points: &[[f64; 2]]) -> Vec<Vec2> {
    /// Meters in a degree of latitude
    const DEGREE: f64 = 111_195.0;
    /// Meters: a hover is a dot, not the noise of its positions made large
    const LEAST: f64 = 30.0;
    let Some(&[lat0, lon0]) = points.first() else {
        return Vec::new();
    };
    let east = DEGREE * lat0.to_radians().cos();
    let flat = points.iter().map(|[lat, lon]| {
        // Going on across the antimeridian
        let lon = (lon - lon0 + 540.0).rem_euclid(360.0) - 180.0;
        [lon * east, (lat0 - lat) * DEGREE]
    });
    let flat: Vec<[f64; 2]> = flat.collect();
    let ends = |axis: usize| {
        let values = flat.iter().map(|point| point[axis]);
        let start = (f64::INFINITY, f64::NEG_INFINITY);
        values.fold(start, |(low, high), v| (low.min(v), high.max(v)))
    };
    let ((left, right), (top, bottom)) = (ends(0), ends(1));
    let side = (right - left).max(bottom - top).max(LEAST);
    let place = |[x, y]: [f64; 2]| {
        let x = (x - (left + right) / 2.0) / side;
        let y = (y - (top + bottom) / 2.0) / side;
        Vec2::new(x as f32, y as f32)
    };
    flat.into_iter().map(place).collect()
}

/// The dates of the flights shown
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Period {
    #[default]
    Any,
    LastDays(i64),
    Year(i16),
    /// Of a year, from 1
    Month(i16, i8),
}

impl Period {
    pub fn choices(now: &ZonedDateTime) -> Vec<Period> {
        let years = (0..5).map(|ago| Period::Year(now.year() - ago));
        [Period::Any, Period::LastDays(7), Period::LastDays(30)]
            .into_iter()
            .chain(years)
            .collect()
    }

    pub fn label(self) -> String {
        match self {
            Period::Any => "Any date".into(),
            Period::LastDays(days) => format!("Last {days} days"),
            Period::Year(year) => year.to_string(),
            Period::Month(year, month) => Date::new(year, month, 1)
                .map_or_else(|_| year.to_string(), |d| d.strftime("%B %Y").to_string()),
        }
    }

    /// From the first time to the second, which is out
    fn bounds(self, now: &ZonedDateTime) -> (Option<Timestamp>, Option<Timestamp>) {
        let first = |year: i16, month: i8| {
            let day = Date::new(year, month, 1).ok()?;
            let start = day.to_zoned_datetime(now.time_zone().clone());
            Some(start.ok()?.timestamp())
        };
        match self {
            Period::Any => (None, None),
            Period::LastDays(days) => {
                let from = now.checked_sub(days.days()).and_then(|d| d.start_of_day());
                (from.ok().map(|from| from.timestamp()), None)
            }
            Period::Year(year) => (first(year, 1), first(year + 1, 1)),
            Period::Month(year, 12) => (first(year, 12), first(year + 1, 1)),
            Period::Month(year, month) => (first(year, month), first(year, month + 1)),
        }
    }
}

/// What the lists beside the flights show
#[derive(Default)]
pub struct Facts {
    pub info: Option<LibraryInfo>,
    pub tags: Vec<TagCount>,
    pub equipment: Vec<Equipment>,
    /// Those who added flights
    pub people: Vec<PersonCount>,
    /// How many flights are in the trash
    pub trash: u64,
}

/// Flights found, from the first one or from where those before end
#[derive(Default)]
pub struct Found {
    pub rows: Vec<Row>,
    pub total: Option<u64>,
    pub next: Option<String>,
}

/// What is typed of the flight shown, until it is kept
#[derive(Default)]
pub struct Draft {
    pub id: String,
    pub name: String,
    pub notes: String,
    /// Those of the flight it started from
    was: (String, String),
}

impl Draft {
    fn of(flight: &FlightRow) -> Draft {
        let name = flight.name.clone().unwrap_or_default();
        let notes = flight.notes.clone().unwrap_or_default();
        Draft {
            id: flight.id.clone(),
            was: (name.clone(), notes.clone()),
            name,
            notes,
        }
    }

    /// The change to make, none when nothing was typed. Once given, it isn't given again.
    pub fn take(&mut self) -> Option<Edit> {
        let mut edit = Edit::default();
        if self.name.trim() != self.was.0.trim() {
            edit.set.name = Some(self.name.trim().to_owned());
            self.was.0 = self.name.trim().to_owned();
        }
        if self.notes != self.was.1 {
            edit.set.notes = Some(self.notes.clone());
            let notes = std::mem::replace(&mut self.was.1, self.notes.clone());
            edit.was = Some(Was { notes });
        }
        (edit.set != Default::default()).then_some(edit)
    }

    /// The flight as it is now: what isn't being typed follows it
    fn follow(&mut self, flight: &FlightRow) {
        let now = Draft::of(flight);
        if self.name.trim() == self.was.0.trim() {
            self.name = now.name;
            self.was.0 = now.was.0;
        }
        if self.notes == self.was.1 {
            self.notes = now.notes;
            self.was.1 = now.was.1;
        }
    }
}

/// The date being typed of a flight whose log tells none
pub struct Dating {
    pub id: String,
    pub was: String,
    pub text: String,
    pub focus: bool,
    /// It was left with something that isn't a date
    pub wrong: bool,
    pub calendar: Calendar,
}

impl Dating {
    pub fn new(id: &str, was: String) -> Dating {
        Dating {
            id: id.to_owned(),
            text: was.clone(),
            was,
            focus: true,
            wrong: false,
            calendar: Calendar::default(),
        }
    }

    /// The day typed so far
    pub fn day(&self) -> Option<Date> {
        let day = self.text.split_whitespace().next()?;
        Date::strptime("%Y-%m-%d", day).ok()
    }

    pub fn time(&self) -> Option<Time> {
        let time = self.text.split_whitespace().last()?;
        Time::strptime("%H:%M", time).ok()
    }

    /// Writes what was clicked in the calendar, the rest as it was typed
    pub fn set(&mut self, pick: Pick) {
        let (mut day, mut time) = (self.day(), self.time());
        let (hour, minute) = time.map_or((0, 0), |time| (time.hour(), time.minute()));
        match pick {
            Pick::Day(clicked) => day = Some(clicked),
            Pick::Hour(hour) => time = Time::new(hour, minute, 0, 0).ok(),
            Pick::Minute(minute) => time = Time::new(hour, minute, 0, 0).ok(),
            Pick::Done => return,
        }
        let day = day.map(|day| day.to_string());
        let time = time.map(|time| time.strftime("%H:%M").to_string());
        let parts: Vec<String> = day.into_iter().chain(time).collect();
        self.text = parts.join(" ");
        self.wrong = false;
        self.calendar.month = None;
    }

    /// The change to make, an empty date to have none again. None when nothing was typed, an
    /// error when it isn't a date.
    pub fn change(&self) -> Result<Option<Edit>, ()> {
        let typed = self.text.trim();
        if typed == self.was {
            return Ok(None);
        }
        let start = match typed.is_empty() {
            true => String::new(),
            false => read_date(typed, &TimeZone::system(), Timestamp::now()).ok_or(())?,
        };
        let mut edit = Edit::default();
        edit.set.start = Some(start);
        Ok(Some(edit))
    }
}

/// The date typed, as a library takes it: that of the clocks here. A day alone is enough.
fn read_date(text: &str, zone: &TimeZone, now: Timestamp) -> Option<String> {
    let text = text.trim();
    let at = DateTime::strptime("%Y-%m-%d %H:%M", text).ok();
    let at = at.or_else(|| {
        Some(
            Date::strptime("%Y-%m-%d", text)
                .ok()?
                .to_datetime(Time::midnight()),
        )
    })?;
    let at = at.to_zoned_datetime(zone.clone()).ok()?;
    // A flight was flown
    (at.timestamp() <= now).then(|| at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string())
}

/// The name of an aircraft or a battery being typed
pub struct Naming {
    pub kind: EquipmentKind,
    pub serial: String,
    pub name: String,
    pub focus: bool,
}

/// How the list of the flights is shown
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fold {
    Whole,
    Between,
    /// Beside the player
    Folded,
}

pub struct Shelf {
    /// Which opening it is: what an earlier one asked is let go
    pub serial: u64,
    pub handle: Handle,
    pub facts: Facts,

    pub rows: Vec<Row>,
    /// Of all the pages
    pub total: usize,
    pub next: Option<String>,
    /// Where each flight shown is in `rows`
    index: HashMap<String, usize>,
    /// The top of each flight in the list, with the names of the months, and where these are
    pub tops: Vec<f32>,
    pub months: Vec<(f32, String)>,

    pub query: Query,
    pub period: Period,
    pub sort: Sort,
    pub descending: bool,
    /// What the flights in `rows` were last asked with: an older answer is let go
    pub asked: u64,
    /// Flights are being asked
    pub asking: bool,
    /// The filters or the order changed: the flights are to be asked again
    pub changed: bool,
    /// The totals of those that fit the filters, and what was typed or chosen of them
    pub stats: Option<Stats>,
    pub overview: Choices,
    /// They are to be asked again, once they are on the screen
    pub stats_old: bool,
    /// The last time they were asked: an older answer is let go
    pub stats_asked: u64,
    /// The same flights on the map
    pub map: Mapped,
    /// How many flights the list wants
    pub wanted: usize,
    /// All are to be chosen, once they are there
    pub choose_all: bool,
    /// What the filters ask was never seen here, and the server can't be reached
    pub unseen: bool,
    /// The list goes back to its top
    pub to_top: bool,
    /// The list goes to the flight chosen by the keyboard
    pub to_chosen: bool,
    /// The list beside the player goes to the flight that is open
    pub to_open: bool,
    /// How far the list is scrolled, and how it was shown: it is as far when it folds and unfolds
    pub scroll: (Fold, f32),
    /// How high the filters were over the list
    pub filters_height: f32,

    pub chosen: BTreeSet<String>,
    /// Where a choice of several starts
    anchor: Option<String>,
    /// The last one chosen: where the arrows go on from
    head: Option<String>,

    pub draft: Draft,
    /// The tag being typed
    pub tag: Option<String>,
    pub naming: Option<Naming>,
    pub dating: Option<Dating>,
    /// The name being typed for all those chosen
    pub common_name: String,
    /// The field of the search takes the keyboard
    pub search: bool,
}

impl Shelf {
    pub fn new(serial: u64, handle: Handle) -> Shelf {
        Shelf {
            serial,
            handle,
            facts: Facts::default(),
            rows: Vec::new(),
            total: 0,
            next: None,
            index: HashMap::new(),
            tops: Vec::new(),
            months: Vec::new(),
            query: Query::default(),
            period: Period::Any,
            sort: Sort::Start,
            descending: true,
            asked: 0,
            asking: false,
            changed: true,
            stats: None,
            overview: Choices::default(),
            stats_old: true,
            stats_asked: 0,
            map: Mapped::default(),
            wanted: AHEAD,
            choose_all: false,
            unseen: false,
            to_top: false,
            to_chosen: false,
            to_open: false,
            scroll: (Fold::Whole, 0.0),
            filters_height: 0.0,
            chosen: BTreeSet::new(),
            anchor: None,
            head: None,
            draft: Draft::default(),
            tag: None,
            naming: None,
            dating: None,
            common_name: String::new(),
            search: false,
        }
    }

    pub fn row(&self, id: &str) -> Option<&Row> {
        let row = self.index.get(id).and_then(|at| self.rows.get(*at));
        row.or_else(|| self.map.row(id))
    }

    /// A flight that is shown, in the list or among the records
    pub fn flight(&self, id: &str) -> Option<&FlightRow> {
        let records = self.stats.as_ref().map(|stats| &stats.records);
        let records = records.map(|r| [&r.longest, &r.farthest, &r.highest, &r.fastest]);
        let mut records = records.into_iter().flatten().flatten();
        let row = self.row(id).map(|row| &row.flight);
        row.or_else(|| records.find(|flight| flight.id == id))
    }

    /// The views of the library, its list first
    pub fn views(&self) -> Vec<LibraryView> {
        let has = self.has();
        let all = [
            (LibraryView::List, true),
            (LibraryView::Overview, has.stats),
            (LibraryView::Map, has.map),
        ];
        let all = all.into_iter().filter(|(_, has)| *has);
        all.map(|(view, _)| view).collect()
    }

    /// The view shown when this one is wanted: the trash is always a list
    pub fn view(&self, wanted: LibraryView) -> LibraryView {
        match !self.query.trash && self.views().contains(&wanted) {
            true => wanted,
            false => LibraryView::List,
        }
    }

    /// The flights of a place of the map, one of them to choose
    pub fn found_here(&mut self, bounds: Bounds, choose: Option<String>, found: Found) {
        let total = found.total.map_or(found.rows.len(), |total| total as usize);
        self.map.here = Some(Here {
            bounds,
            total: total.max(found.rows.len()),
            rows: found.rows,
        });
        let choose = choose.filter(|id| self.row(id).is_some());
        match choose {
            Some(id) => self.choose(&id),
            None => self.let_go(),
        }
    }

    /// Those chosen that are gone aren't any more, once all the flights are there
    fn let_go(&mut self) {
        if self.next.is_none() {
            let (index, map) = (&self.index, &self.map);
            let there = |id: &String| index.contains_key(id) || map.row(id).is_some();
            self.chosen.retain(there);
        }
    }

    /// Where a flight is in the list
    pub fn position(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    /// The filters or the order were changed: from the top again
    pub fn filter(&mut self) {
        self.changed = true;
        self.to_top = true;
        self.wanted = AHEAD;
        self.map.fit = true;
        self.map.here = None;
    }

    /// Whether a filter is on, the trash left out
    pub fn is_filtered(&self) -> bool {
        let all = Query {
            trash: self.query.trash,
            ..Query::default()
        };
        self.query != all || self.period != Period::Any
    }

    /// Whether one of the filters at the left is: the words are over the library
    pub fn is_ticked(&self) -> bool {
        let query = &self.query;
        let ticked = [
            &query.tags,
            &query.people,
            &query.aircraft,
            &query.batteries,
        ];
        self.period != Period::Any || ticked.iter().any(|ticked| !ticked.is_empty())
    }

    /// The words stay
    pub fn untick(&mut self) {
        self.period = Period::Any;
        self.query.tags.clear();
        self.query.people.clear();
        self.query.aircraft.clear();
        self.query.batteries.clear();
        self.filter();
    }

    /// Whether the library has no flight at all, not even in the trash
    pub fn is_empty(&self) -> bool {
        let info = self.facts.info.as_ref();
        info.is_some_and(|info| info.count == Some(0))
            && self.rows.is_empty()
            && self.facts.trash == 0
            && !self.asking
            && !self.unseen
            && !self.is_filtered()
    }

    pub fn clear_filters(&mut self) {
        self.query = Query::default();
        self.period = Period::Any;
        self.filter();
    }

    /// What to ask, with the dates as of now
    pub fn question(&self) -> (Query, Page) {
        let (from, to) = self.period.bounds(&ZonedDateTime::now());
        let query = Query {
            from,
            to,
            ..self.query.clone()
        };
        let page = Page {
            sort: self.sort,
            descending: self.descending,
            ..Page::default()
        };
        (query, page)
    }

    /// The flights found, in place of those there or after them
    pub fn found(&mut self, found: Found, after: bool) {
        self.unseen = false;
        if !after {
            self.rows.clear();
            self.index.clear();
        }
        for row in found.rows {
            // One that moved between two pages is shown once
            if !self.index.contains_key(&row.flight.id) {
                self.index.insert(row.flight.id.clone(), self.rows.len());
                self.rows.push(row);
            }
        }
        self.next = found.next;
        self.total = match (&self.next, found.total) {
            (Some(_), Some(total)) => (total as usize).max(self.rows.len()),
            _ => self.rows.len(),
        };
        self.lay_out();
        if self.choose_all && self.next.is_none() {
            self.choose_all = false;
            self.chosen = self.index.keys().cloned().collect();
        }
        self.let_go();
    }

    /// Places the flights, under the names of their months when they are in the order of time
    fn lay_out(&mut self) {
        self.tops.clear();
        self.months.clear();
        let mut y = 0.0;
        let mut month = String::new();
        for row in &self.rows {
            if self.sort == Sort::Start {
                let start = row.start();
                let its = start.map_or("No date".into(), |s| s.strftime("%B %Y").to_string());
                if its != month {
                    self.months.push((y, its.clone()));
                    month = its;
                    y += MONTH;
                }
            }
            self.tops.push(y);
            y += ROW;
        }
    }

    /// Of the whole list, with the flights that are still to come
    pub fn height(&self) -> f32 {
        let there = self.tops.last().map_or(0.0, |top| top + ROW);
        there + (self.total - self.rows.len()) as f32 * ROW
    }

    /// The flights between two heights of the list
    pub fn between(&self, top: f32, bottom: f32) -> std::ops::Range<usize> {
        let first = self.tops.partition_point(|y| y + ROW <= top);
        let last = self.tops.partition_point(|y| *y < bottom);
        first..last.max(first)
    }

    /// More flights are asked when those down to this height aren't all there
    pub fn want(&mut self, bottom: f32) {
        let there = self.tops.last().map_or(0.0, |top| top + ROW);
        let missing = ((bottom - there) / ROW).max(0.0) as usize;
        let seen = self.between(bottom - ROW, bottom).end;
        self.wanted = self.wanted.max(seen + missing + AHEAD);
    }

    /// The only flight chosen
    pub fn one(&self) -> Option<&Row> {
        match self.chosen.len() {
            1 => self.row(self.chosen.first()?),
            _ => None,
        }
    }

    pub fn choose(&mut self, id: &str) {
        self.chosen = BTreeSet::from([id.to_owned()]);
        self.anchor = Some(id.to_owned());
        self.head = Some(id.to_owned());
        self.common_name.clear();
        self.tag = None;
        self.naming = None;
    }

    /// Adds a flight to those chosen, or takes it off
    pub fn toggle(&mut self, id: &str) {
        if !self.chosen.remove(id) {
            self.chosen.insert(id.to_owned());
        }
        self.anchor = Some(id.to_owned());
        self.head = Some(id.to_owned());
        self.tag = None;
        self.naming = None;
    }

    /// Chooses from where the choice started to this flight
    pub fn extend(&mut self, id: &str) {
        let at = |id: &Option<String>| self.index.get(id.as_deref()?).copied();
        let (Some(from), Some(&to)) = (at(&self.anchor), self.index.get(id)) else {
            return self.choose(id);
        };
        let rows = &self.rows[from.min(to)..=from.max(to)];
        self.chosen = rows.iter().map(|row| row.flight.id.clone()).collect();
        self.head = Some(id.to_owned());
        self.tag = None;
        self.naming = None;
    }

    /// The flight above, -1, or under, 1, the last one chosen
    pub fn step(&mut self, by: isize, extend: bool) {
        let head = self.head.as_ref().and_then(|id| self.index.get(id));
        let to = match head {
            Some(at) => at.saturating_add_signed(by).min(self.rows.len().max(1) - 1),
            None => 0,
        };
        let Some(id) = self.rows.get(to).map(|row| row.flight.id.clone()) else {
            return;
        };
        match extend {
            true => self.extend(&id),
            false => self.choose(&id),
        }
        self.to_chosen = true;
    }

    /// The last flight chosen
    pub fn head(&self) -> Option<usize> {
        self.index.get(self.head.as_deref()?).copied()
    }

    /// All those that fit the filters: they are asked first when they aren't all there
    pub fn choose_all(&mut self) {
        self.chosen = self.index.keys().cloned().collect();
        self.choose_all = self.next.is_some();
        if self.choose_all {
            self.wanted = self.wanted.max(self.total);
        }
    }

    pub fn chosen_ids(&self) -> Vec<String> {
        self.chosen.iter().cloned().collect()
    }

    /// What is typed is about the flight chosen. What was typed of another one is given back, to
    /// be kept.
    pub fn follow(&mut self) -> Option<(String, Edit)> {
        let one = self.one().map(|row| &row.flight);
        match one {
            Some(flight) if flight.id == self.draft.id => {
                let flight = flight.clone();
                self.draft.follow(&flight);
                None
            }
            one => {
                let new = one.map(Draft::of).unwrap_or_default();
                let mut old = std::mem::replace(&mut self.draft, new);
                Some((old.id.clone(), old.take()?))
            }
        }
    }

    pub fn has(&self) -> dronerefly_library::Features {
        self.facts.info.as_ref().map(|i| i.has).unwrap_or_default()
    }

    /// Since when the server can't be reached
    #[cfg(not(target_arch = "wasm32"))]
    pub fn away(&self) -> Option<Away> {
        self.handle.kept.as_ref()?.away()
    }

    pub fn is_away(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.away().is_some();
        #[cfg(target_arch = "wasm32")]
        false
    }

    /// Nothing while the server can't be reached
    pub fn can(&self) -> dronerefly_library::Rights {
        if self.is_away() {
            return dronerefly_library::Rights::default();
        }
        self.facts.info.as_ref().map(|i| i.can).unwrap_or_default()
    }

    /// Whether the user may change all those chosen
    pub fn can_edit(&self) -> bool {
        let can = self.can();
        can.edit || can.edit_own && self.all_own()
    }

    pub fn can_delete(&self) -> bool {
        let can = self.can();
        can.delete || can.delete_own && self.all_own()
    }

    fn all_own(&self) -> bool {
        let own = |id: &String| self.row(id).is_some_and(|row| row.flight.own);
        !self.chosen.is_empty() && self.chosen.iter().all(own)
    }

    /// What an aircraft or a battery is called: its name, else its model. Two of one model are
    /// told apart by the end of their serial, or by a number when serials are hidden.
    pub fn equipment_name(&self, kind: EquipmentKind, serial: &str) -> Option<String> {
        let one = (self.facts.equipment.iter()).find(|e| e.kind == kind && e.serial == serial)?;
        if let Some(name) = &one.name {
            return Some(name.clone());
        }
        let model = one.model.as_deref()?;
        let same = |e: &&Equipment| {
            e.kind == kind && e.name.is_none() && e.model.as_deref() == Some(model)
        };
        if self.facts.equipment.iter().filter(same).count() < 2 {
            return Some(model.to_owned());
        }
        let count = serial.chars().count();
        let end: String = serial.chars().skip(count.saturating_sub(4)).collect();
        Some(format!("{model} …{end}"))
    }

    pub fn aircraft_name(&self, flight: &FlightRow) -> Option<String> {
        let serial = flight.aircraft.serial.as_deref();
        serial
            .and_then(|serial| self.equipment_name(EquipmentKind::Aircraft, serial))
            .or_else(|| flight.aircraft.model.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dronerefly_library::Readers;
    use dronerefly_library_local::{MemoryFolder, StoredLibrary};

    fn shelf(count: usize, total: usize) -> Shelf {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let folder = MemoryFolder::default();
        let library = StoredLibrary::create(db, folder, "Test", Readers::default()).unwrap();
        let mut shelf = Shelf::new(1, Handle::new(library));
        shelf.found(found(0..count, total), false);
        shelf
    }

    /// Flights ten days apart, the latest first
    fn found(ids: std::ops::Range<usize>, total: usize) -> Found {
        let rows = ids.clone().map(|i| {
            let start = "2026-12-20T10:00:00Z".parse::<Timestamp>().unwrap();
            Row::from(FlightRow {
                id: format!("{i:05}"),
                start: Some(start - (240 * i as i64).hours()),
                ..FlightRow::default()
            })
        });
        Found {
            rows: rows.collect(),
            total: Some(total as u64),
            next: (ids.end < total).then(|| "more".into()),
        }
    }

    #[test]
    fn a_click_in_the_calendar_keeps_the_rest_of_the_date() {
        let mut dating = Dating::new("1", String::new());
        assert_eq!((dating.day(), dating.time()), (None, None));
        let picks = [
            (Pick::Day(Date::constant(2024, 4, 13)), "2024-04-13"),
            (Pick::Hour(16), "2024-04-13 16:00"),
            (Pick::Minute(5), "2024-04-13 16:05"),
            (Pick::Day(Date::constant(2023, 12, 1)), "2023-12-01 16:05"),
            (Pick::Hour(8), "2023-12-01 08:05"),
        ];
        for (pick, text) in picks {
            dating.set(pick);
            assert_eq!(dating.text, text);
        }
        // The time first
        dating.text.clear();
        dating.set(Pick::Hour(8));
        assert_eq!(dating.text, "08:00");
        dating.set(Pick::Day(Date::constant(2024, 4, 13)));
        assert_eq!(dating.text, "2024-04-13 08:00");
    }

    #[test]
    fn a_date_is_typed_with_its_time_or_not() {
        let zone = TimeZone::fixed(jiff::tz::offset(2));
        let now: Timestamp = "2026-12-26T12:00:00Z".parse().unwrap();
        let read = |text: &str| read_date(text, &zone, now);
        let expected = Some("2024-04-13T16:03:00+02:00".to_owned());
        assert_eq!(read(" 2024-04-13 16:03 "), expected);
        let day = Some("2024-04-13T00:00:00+02:00".to_owned());
        assert_eq!(read("2024-04-13"), day);
        for wrong in [
            "",
            "yesterday",
            "2024-13-01",
            "2024-02-30 10:00",
            "2027-01-01",
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn flights_are_placed_under_their_months() {
        let mut shelf = shelf(5, 100);
        let months: Vec<&str> = shelf.months.iter().map(|(_, name)| &**name).collect();
        assert_eq!(months, ["December 2026", "November 2026"]);
        // Two in December, then three
        assert_eq!(shelf.tops[0], MONTH);
        assert_eq!(shelf.tops[2], 2.0 * MONTH + 2.0 * ROW);
        assert_eq!(shelf.height(), 2.0 * MONTH + 100.0 * ROW);
        assert_eq!(shelf.between(MONTH + 1.0, MONTH + ROW), 0..1);
        assert_eq!(shelf.between(0.0, 1e6), 0..5);
        // The end of the list wants them all
        let bottom = shelf.height();
        shelf.want(bottom);
        assert!(shelf.wanted >= 100);
    }

    #[test]
    fn flights_are_chosen_one_by_one_or_between_two() {
        let mut shelf = shelf(10, 10);
        shelf.choose("00002");
        shelf.extend("00005");
        assert_eq!(shelf.chosen.len(), 4);
        shelf.extend("00001");
        assert_eq!(shelf.chosen_ids(), ["00001", "00002"]);
        shelf.toggle("00009");
        shelf.toggle("00001");
        assert_eq!(shelf.chosen_ids(), ["00002", "00009"]);
        shelf.choose("00009");
        shelf.step(1, false);
        assert_eq!(shelf.chosen_ids(), ["00009"]);
        shelf.step(-1, true);
        assert_eq!(shelf.chosen.len(), 2);
    }

    #[test]
    fn all_are_chosen_once_they_are_there() {
        let mut shelf = shelf(5, 12);
        shelf.choose_all();
        assert_eq!(shelf.chosen.len(), 5);
        assert!(shelf.wanted >= 12);
        shelf.found(found(5..12, 12), true);
        assert_eq!(shelf.chosen.len(), 12);
        // What the filters leave out is no longer chosen
        shelf.found(found(0..3, 3), false);
        assert_eq!(shelf.chosen.len(), 3);
    }

    #[test]
    fn what_is_typed_is_kept_when_another_flight_is_chosen() {
        let mut shelf = shelf(3, 3);
        shelf.choose("00000");
        assert!(shelf.follow().is_none());
        shelf.draft.name = "Harbour ".into();
        // A change made elsewhere doesn't take what is being typed
        shelf.found(found(0..3, 3), false);
        assert!(shelf.follow().is_none());
        assert_eq!(shelf.draft.name, "Harbour ");
        shelf.choose("00001");
        let (id, edit) = shelf.follow().unwrap();
        assert_eq!((&*id, edit.set.name.as_deref()), ("00000", Some("Harbour")));
        assert!(edit.was.is_none() && shelf.follow().is_none());
    }

    #[test]
    fn a_small_track_fills_its_square_and_a_hover_is_a_dot() {
        let line = square(&[[45.0, 5.0], [45.01, 5.0]]);
        assert_eq!(line, [Vec2::new(0.0, 0.5), Vec2::new(0.0, -0.5)]);
        let hover = square(&[[45.0, 5.0], [45.00001, 5.0]]);
        assert!((hover[0] - hover[1]).length() < 0.05);
        assert!(square(&[]).is_empty());
    }

    #[test]
    fn a_year_starts_and_ends_at_new_year() {
        let now: ZonedDateTime = "2026-12-26T12:00:00+01:00[+01:00]".parse().unwrap();
        let (from, to) = Period::Year(2025).bounds(&now);
        assert_eq!(from.unwrap().to_string(), "2024-12-31T23:00:00Z");
        assert_eq!(to.unwrap().to_string(), "2025-12-31T23:00:00Z");
        let (from, to) = Period::Month(2025, 12).bounds(&now);
        assert_eq!(from.unwrap().to_string(), "2025-11-30T23:00:00Z");
        assert_eq!(to.unwrap().to_string(), "2025-12-31T23:00:00Z");
        assert_eq!(Period::Month(2025, 12).label(), "December 2025");
        let (from, to) = Period::LastDays(7).bounds(&now);
        assert_eq!(from.unwrap().to_string(), "2026-12-18T23:00:00Z");
        assert!(to.is_none());
    }
}
