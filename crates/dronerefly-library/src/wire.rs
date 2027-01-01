//! The remote interface: what a server and its clients send each other, over HTTP. Both are made of
//! this, so that a library on a server is the same as one on this computer.
//!
//! What isn't known is ignored by both sides.

use dronerefly_flight_log::Keychains;
use form_urlencoded::{parse, Serializer};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{
    Added, Bounds, Edit, Equipment, FlightRow, LibraryError, LibraryInfo, MapView, NewFlight, Page,
    PersonCount, Query, TagCount,
};

/// Version of the interface
pub const VERSION: &str = "1.0";

/// The most flights of one change
pub const MAX_IDS: usize = 10_000;

/// The parts of the form that adds a flight: what is said of it, a [`Said`], and its file
pub const SAID_PART: &str = "flight";
pub const FILE_PART: &str = "file";

/// What a service says of itself, to anyone
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Service {
    /// Version of the interface
    pub dronerefly: String,
    pub name: String,
    /// Version of the server
    #[serde(default)]
    pub server: Option<String>,
    /// The ways to sign in: `oauth`, or `token` for one typed by hand
    #[serde(default)]
    pub auth: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuth>,
}

/// Where one signs in with a browser: an authorization code with PKCE. Relative to the address of
/// the service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuth {
    pub authorize: String,
    pub token: String,
    /// Where a device signs out
    #[serde(default)]
    pub revoke: Option<String>,
}

/// What the app calls itself when it signs in
pub const CLIENT: &str = "dronerefly";

/// The libraries an account can open
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Libraries {
    /// Who is signed in
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Person>,
    /// The page where libraries are made, for those who may, relative to the address of the service
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manage: Option<String>,
    pub libraries: Vec<LibraryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    /// The page of their account, relative to the address of the service
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryEntry {
    #[serde(flatten)]
    pub info: LibraryInfo,
    /// Relative to the address of the service
    pub url: String,
    /// The page where its members are managed, for those who may
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manage: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tags {
    pub tags: Vec<TagCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct People {
    pub people: Vec<PersonCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllEquipment {
    pub equipment: Vec<Equipment>,
}

/// The name of an aircraft or a battery: none takes it off
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquipmentName {
    pub name: Option<String>,
}

/// The flights to delete, to restore or to purge
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ids {
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub ids: Vec<String>,
    #[serde(flatten)]
    pub edit: Edit,
}

/// What is said of a flight that is added, beside its file
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Said {
    pub name: Option<String>,
    pub notes: Option<String>,
    pub color: Option<String>,
    pub tags: Vec<String>,
    pub keychains: Option<Keychains>,
}

impl Said {
    /// Splits a flight in what is said of it and its file
    pub fn of(flight: NewFlight) -> (Said, dronerefly_import::Source) {
        let said = Said {
            name: flight.name,
            notes: flight.notes,
            color: flight.color,
            tags: flight.tags,
            keychains: flight.keychains,
        };
        (said, flight.file)
    }

    pub fn with(self, file: dronerefly_import::Source) -> NewFlight {
        NewFlight {
            file,
            keychains: self.keychains,
            name: self.name,
            notes: self.notes,
            color: self.color,
            tags: self.tags,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddedFlight {
    pub result: AddedResult,
    pub flight: FlightRow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddedResult {
    New,
    AlreadyThere,
    Restored,
}

impl From<Added> for AddedFlight {
    fn from(added: Added) -> Self {
        let (result, flight) = match added {
            Added::New(row) => (AddedResult::New, row),
            Added::AlreadyThere(row) => (AddedResult::AlreadyThere, row),
            Added::Restored(row) => (AddedResult::Restored, row),
        };
        AddedFlight { result, flight }
    }
}

impl From<AddedFlight> for Added {
    fn from(added: AddedFlight) -> Self {
        match added.result {
            AddedResult::New => Added::New(added.flight),
            AddedResult::AlreadyThere => Added::AlreadyThere(added.flight),
            AddedResult::Restored => Added::Restored(added.flight),
        }
    }
}

/// The filters, the page and the view of a call, as the parameters of its address
#[derive(Default)]
pub struct Params(Vec<(&'static str, String)>);

impl Params {
    pub fn query(mut self, query: &Query) -> Self {
        let Query {
            text,
            tags,
            aircraft,
            models,
            batteries,
            colors,
            people,
            from,
            to,
            days,
            bounds,
            unplaced,
            undated,
            trash,
        } = query;
        if !text.is_empty() {
            self.0.push(("text", text.clone()));
        }
        let lists = [
            ("tag", tags),
            ("aircraft", aircraft),
            ("model", models),
            ("battery", batteries),
            ("color", colors),
            ("added_by", people),
        ];
        for (name, values) in lists {
            self.0
                .extend(values.iter().map(|value| (name, value.clone())));
        }
        for (name, at) in [("from", from), ("to", to)] {
            self.0.extend(at.map(|at| (name, at.to_string())));
        }
        self.0
            .extend(days.map(|(first, last)| ("days", format!("{first},{last}"))));
        self.0
            .extend(bounds.map(|bounds| ("bounds", write_bounds(&bounds))));
        for (name, on) in [
            ("unplaced", unplaced),
            ("undated", undated),
            ("trash", trash),
        ] {
            if *on {
                self.0.push((name, "true".into()));
            }
        }
        self
    }

    pub fn page(mut self, page: &Page) -> Self {
        let order = match page.descending {
            true => "desc",
            false => "asc",
        };
        self.0.push(("sort", word(&page.sort)));
        self.0.push(("order", order.into()));
        self.0.push(("limit", page.limit.to_string()));
        self.0
            .extend(page.after.clone().map(|after| ("after", after)));
        self
    }

    /// What is seen of the map: a filter on places goes with it, under another name
    pub fn view(mut self, view: &MapView) -> Self {
        self.0.push(("view", write_bounds(&view.bounds)));
        self.0.push(("zoom", view.zoom.to_string()));
        self
    }

    /// To put after the `?` of an address
    pub fn encode(&self) -> String {
        let mut text = Serializer::new(String::new());
        text.extend_pairs(&self.0);
        text.finish()
    }
}

/// Reads the parameters written by [`Params`]
pub struct Asked(Vec<(String, String)>);

impl Asked {
    pub fn of(encoded: &str) -> Self {
        Asked(parse(encoded.as_bytes()).into_owned().collect())
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let pair = self.0.iter().find(|(known, _)| known == name);
        pair.map(|(_, value)| value.as_str())
    }

    fn all(&self, name: &str) -> Vec<String> {
        let pairs = self.0.iter().filter(|(known, _)| known == name);
        pairs.map(|(_, value)| value.clone()).collect()
    }

    fn read<T>(
        &self,
        name: &str,
        read: impl Fn(&str) -> Option<T>,
    ) -> Result<Option<T>, LibraryError> {
        let value = self.get(name).map(|value| {
            read(value).ok_or_else(|| LibraryError::Other(format!("{value} isn't a \"{name}\"")))
        });
        value.transpose()
    }

    pub fn query(&self) -> Result<Query, LibraryError> {
        let is_on = |name| Ok(self.read(name, |on| on.parse().ok())?.unwrap_or(false));
        Ok(Query {
            text: self.get("text").unwrap_or_default().to_owned(),
            tags: self.all("tag"),
            aircraft: self.all("aircraft"),
            models: self.all("model"),
            batteries: self.all("battery"),
            colors: self.all("color"),
            people: self.all("added_by"),
            from: self.read("from", |at| at.parse().ok())?,
            to: self.read("to", |at| at.parse().ok())?,
            days: self.read("days", |days| {
                let (first, last) = days.split_once(',')?;
                Some((first.parse().ok()?, last.parse().ok()?))
            })?,
            bounds: self.read("bounds", read_bounds)?,
            unplaced: is_on("unplaced")?,
            undated: is_on("undated")?,
            trash: is_on("trash")?,
        })
    }

    pub fn page(&self) -> Result<Page, LibraryError> {
        let page = Page::default();
        let descending = self.read("order", |order| match order {
            "desc" => Some(true),
            "asc" => Some(false),
            _ => None,
        })?;
        let limit = self.read("limit", |limit| limit.parse::<u32>().ok())?;
        Ok(Page {
            sort: self.read("sort", of_word)?.unwrap_or(page.sort),
            descending: descending.unwrap_or(page.descending),
            after: self.get("after").map(str::to_owned),
            limit: limit.unwrap_or(page.limit).clamp(1, crate::MAX_PAGE),
        })
    }

    pub fn view(&self) -> Result<MapView, LibraryError> {
        let zoom = |zoom: &str| zoom.parse().ok().filter(|zoom: &f64| zoom.is_finite());
        Ok(MapView {
            bounds: self.read("view", read_bounds)?.unwrap_or(Bounds::WORLD),
            zoom: self.read("zoom", zoom)?.unwrap_or(0.0),
        })
    }
}

fn write_bounds(bounds: &Bounds) -> String {
    let Bounds {
        south,
        west,
        north,
        east,
    } = bounds;
    format!("{south},{west},{north},{east}")
}

fn read_bounds(text: &str) -> Option<Bounds> {
    let numbers = text.split(',').map(|number| number.trim().parse::<f64>());
    let numbers: Vec<f64> = numbers.collect::<Result<_, _>>().ok()?;
    let [south, west, north, east] = numbers[..] else {
        return None;
    };
    numbers
        .iter()
        .all(|number| number.is_finite())
        .then_some(Bounds {
            south,
            west,
            north,
            east,
        })
}

/// The word that JSON has for a value
pub fn word(value: &impl Serialize) -> String {
    let value = serde_json::to_value(value).ok();
    value
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub fn of_word<T: DeserializeOwned>(word: &str) -> Option<T> {
    serde_json::from_value(word.into()).ok()
}

/// The body of an answer that is an error
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ErrorDetail {
    pub code: String,
    /// For people
    pub message: String,
    /// What isn't there
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The notes as they are now
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// The most bytes of a file
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

/// The status and the body that tell an error. What is wrong with the server itself isn't told: it
/// has the names of its folders.
pub fn write_error(error: &LibraryError) -> (u16, ErrorBody) {
    use LibraryError::*;

    let (status, code) = match error {
        SignedOut => (401, "signed_out"),
        Forbidden => (403, "forbidden"),
        NoAccess => (404, "no_access"),
        NotFound(_) => (404, "not_found"),
        Unsupported => (404, "unsupported"),
        Conflict { .. } => (409, "conflict"),
        TooLarge { .. } => (413, "too_large"),
        UnknownFormat => (415, "unknown_format"),
        Wait(_) => (429, "wait"),
        Full => (507, "full"),
        Other(_) => (400, "refused"),
        Unavailable(_) => (503, "unavailable"),
        Stopped | InUse(_) | Newer | Damaged(_) => (500, "failed"),
    };
    let mut detail = ErrorDetail {
        code: code.into(),
        message: match status {
            500 | 503 => "the server can't open this library: its log tells why".into(),
            _ => error.to_string(),
        },
        ..ErrorDetail::default()
    };
    match error {
        NotFound(id) => detail.id = Some(id.clone()),
        Conflict { notes } => detail.notes = Some(notes.clone()),
        TooLarge { limit } => detail.limit = *limit,
        _ => {}
    }
    (status, ErrorBody { error: detail })
}

/// The error an answer tells: by its body, or by its status alone when what answered isn't a
/// server of this interface, as a proxy
pub fn read_error(status: u16, retry_after: Option<u64>, body: &[u8]) -> LibraryError {
    use LibraryError::*;

    let detail = serde_json::from_slice::<ErrorBody>(body);
    let detail = detail.map(|body| body.error).unwrap_or_default();
    let ErrorDetail {
        code,
        message,
        id,
        notes,
        limit,
    } = detail;
    let told = |without: String| match message.is_empty() {
        true => without,
        false => message.clone(),
    };
    match (code.as_str(), status) {
        ("not_found", _) => NotFound(id.unwrap_or_default()),
        ("unsupported", _) => Unsupported,
        ("conflict", _) => Conflict {
            notes: notes.unwrap_or_default(),
        },
        ("forbidden", _) => Forbidden,
        (_, 401) => SignedOut,
        (_, 403 | 404) => NoAccess,
        (_, 413) => TooLarge { limit },
        (_, 415) => UnknownFormat,
        (_, 429) => Wait(retry_after.unwrap_or(5)),
        (_, 507) => Full,
        (_, 502..=504) => match retry_after {
            Some(seconds) => Wait(seconds),
            None => Unavailable(told(format!("error {status}"))),
        },
        _ => Other(told(format!("the server returned an error ({status})"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sort;

    #[test]
    fn what_is_asked_is_read_back() {
        let bounds = Bounds {
            south: -17.123456789012345,
            west: 178.0,
            north: 0.1 + 0.2,
            east: -179.5,
        };
        let query = Query {
            text: "Forêt & 100% a=b+c#".into(),
            tags: vec!["client a".into(), "été,hiver".into()],
            aircraft: vec!["1581F".into(), "".into()],
            models: vec!["Mavic 2".into()],
            batteries: vec!["4ERPL".into()],
            colors: vec!["#e5484d".into()],
            people: vec!["Chloé B.".into()],
            from: "2026-12-01T10:12:00.123Z".parse().ok(),
            to: "2026-12-02T00:00:00Z".parse().ok(),
            days: "2026-12-01".parse().ok().zip("2026-12-03".parse().ok()),
            bounds: Some(bounds),
            unplaced: true,
            undated: true,
            trash: true,
        };
        let page = Page {
            sort: Sort::MaxHeight,
            descending: false,
            after: Some(r#"["a&b",12]"#.into()),
            limit: 7,
        };
        let view = MapView {
            bounds: Bounds::WORLD,
            zoom: 12.75,
        };
        let params = Params::default().query(&query).page(&page).view(&view);
        let asked = Asked::of(&params.encode());
        assert_eq!(asked.query().unwrap(), query);
        assert_eq!(asked.page().unwrap(), page);
        assert_eq!(asked.view().unwrap(), view);

        let nothing = Asked::of(&Params::default().query(&Query::default()).encode());
        assert_eq!(nothing.query().unwrap(), Query::default());
        assert_eq!(nothing.page().unwrap(), Page::default());
    }

    #[test]
    fn a_wrong_parameter_is_refused_and_an_unknown_one_ignored() {
        for wrong in [
            "from=yesterday",
            "days=2026-12-01",
            "bounds=1,2,3",
            "bounds=1,2,3,NaN",
        ] {
            assert!(Asked::of(wrong).query().is_err(), "{wrong}");
        }
        assert!(Asked::of("sort=smell").page().is_err());
        assert!(Asked::of("zoom=inf").view().is_err());
        assert_eq!(Asked::of("moon=full").query().unwrap(), Query::default());
        // Never more than a page
        assert_eq!(Asked::of("limit=4000000").page().unwrap().limit, 1000);
    }

    #[test]
    fn errors_are_read_back() {
        use LibraryError::*;

        let errors = [
            SignedOut,
            Forbidden,
            NoAccess,
            NotFound("83112".into()),
            Unsupported,
            Conflict {
                notes: "Windy".into(),
            },
            TooLarge { limit: Some(12) },
            UnknownFormat,
            Wait(12),
            Full,
            Other("red isn't a color".into()),
        ];
        for error in errors {
            let (status, body) = write_error(&error);
            let body = serde_json::to_vec(&body).unwrap();
            assert_eq!(read_error(status, Some(12), &body), error);
        }
        let (_, body) = write_error(&Damaged("/data/libraries/club".into()));
        assert!(!body.error.message.contains("/data"));
        // From a proxy
        let page = b"<html>";
        assert_eq!(read_error(401, None, page), SignedOut);
        assert_eq!(read_error(503, Some(3), page), Wait(3));
        assert!(matches!(read_error(502, None, page), Unavailable(_)));
    }
}
