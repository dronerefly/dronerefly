//! What `js/flight.js` calls: see there for the order.

use std::cell::RefCell;

use dronerefly_flight_log::{
    find_local_time, json, needs_local_time, Channel, Column, Error, ErrorCode, Export,
    ExportFlight, Format, FramesOptions, LogFormat, OptionsError, SeriesOptions, TimeZones,
};
use js_sys::{Array, Float64Array, Int32Array, Object, Reflect};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wasm_bindgen::prelude::*;

thread_local! {
    /// Read once, for every flight
    static ZONES: RefCell<Option<TimeZones>> = const { RefCell::new(None) };
}

fn to_js<T: Serialize + ?Sized>(value: &T) -> JsValue {
    value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .unwrap_or(JsValue::NULL)
}

/// An `Error` with its code, or a `RangeError` for what can't be asked
fn js_error(error: Error) -> JsValue {
    if error.code == ErrorCode::InvalidOptions {
        return range_error(&error.message);
    }
    let js = js_sys::Error::new(&error.message);
    let _ = Reflect::set(&js, &"code".into(), &error.code.id().into());
    js.into()
}

fn refused(error: OptionsError) -> JsValue {
    range_error(&error.to_string())
}

fn range_error(message: &str) -> JsValue {
    js_sys::RangeError::new(message).into()
}

fn no_format<'a>(format: &str, ids: impl Iterator<Item = &'a str>) -> JsValue {
    let ids: Vec<_> = ids.collect();
    let message = format!("No format `{format}`: {}.", ids.join(", "));
    js_error(Error::new(ErrorCode::UnknownFormat, message))
}

fn object(fields: &[(&str, JsValue)]) -> JsValue {
    let object = Object::new();
    for (name, value) in fields {
        let _ = Reflect::set(&object, &(*name).into(), value);
    }
    object.into()
}

/// The options of `frames`, `series` and `export` together
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Options {
    rate: Option<f64>,
    stream: Option<String>,
    channels: Option<Vec<String>>,
    from: Option<f64>,
    to: Option<f64>,
    points: Option<f64>,
    name: Option<String>,
    serials: Option<bool>,
    images: Option<bool>,
    compact: Option<bool>,
}

impl Options {
    fn new(options: JsValue) -> Result<Options, JsValue> {
        if options.is_undefined() || options.is_null() {
            return Ok(Options::default());
        }
        serde_wasm_bindgen::from_value(options)
            .map_err(|error| js_sys::TypeError::new(&format!("wrong options: {error}")).into())
    }

    fn series(&self) -> SeriesOptions {
        SeriesOptions {
            rate: self.rate,
            from: self.from,
            to: self.to,
            // One that is no number of points is 0, which is refused
            points: self.points.map(|points| points as usize),
        }
    }

    fn frames(&self, flight: &dronerefly_flight_log::Flight) -> Result<FramesOptions, JsValue> {
        let channels = self.channels.as_ref().map(|ids| {
            let channels = ids.iter().map(|id| channel(flight, id));
            channels.collect::<Result<_, _>>()
        });
        Ok(FramesOptions {
            rate: self.rate,
            stream: self.stream.clone(),
            channels: channels.transpose()?,
            from: self.from,
            to: self.to,
        })
    }
}

fn channel(flight: &dronerefly_flight_log::Flight, id: &str) -> Result<Channel, JsValue> {
    let channel = flight.channel(id);
    channel.ok_or_else(|| range_error(&format!("no channel `{id}`")))
}

#[wasm_bindgen]
pub struct Log(dronerefly_flight_log::Log);

#[wasm_bindgen]
impl Log {
    /// The format is found from the file when it isn't given
    #[wasm_bindgen(constructor)]
    pub fn new(name: &str, bytes: Vec<u8>, format: Option<String>) -> Result<Log, JsValue> {
        let log = match format {
            Some(id) => {
                let Some(format) = LogFormat::from_id(&id) else {
                    let ids = LogFormat::ALL.iter().map(|format| format.id());
                    return Err(no_format(&id, ids));
                };
                dronerefly_flight_log::Log::with_format(name, bytes, format)
            }
            None => dronerefly_flight_log::Log::new(name, bytes),
        };
        log.map(Log).map_err(js_error)
    }

    /// What to ask DJI for, in order, until it accepts one
    pub fn requests(&self) -> Result<JsValue, JsValue> {
        Ok(to_js(&self.0.requests().map_err(js_error)?))
    }

    pub fn import(&self, keychains: JsValue) -> Result<Flight, JsValue> {
        let keychains = if keychains.is_undefined() || keychains.is_null() {
            None
        } else {
            let read = serde_wasm_bindgen::from_value(keychains);
            Some(read.map_err(|error| {
                let message = format!("these aren't keychains as DJI gives them: {error}");
                js_error(Error::new(ErrorCode::KeychainsFailed, message))
            })?)
        };
        let flight = self.0.import(keychains).map_err(js_error)?;
        Ok(Flight(flight))
    }
}

#[wasm_bindgen]
pub struct Flight(dronerefly_flight_log::Flight);

#[wasm_bindgen]
impl Flight {
    /// Whether `findLocalTime` would find something to look for
    #[wasm_bindgen(js_name = needsLocalTime)]
    pub fn needs_local_time(&self) -> bool {
        needs_local_time(&self.0)
    }

    /// Nothing without the map: see `setTimeZones`
    #[wasm_bindgen(js_name = findLocalTime)]
    pub fn find_local_time(&mut self) {
        ZONES.with_borrow(|zones| {
            if let Some(zones) = zones {
                find_local_time(&mut self.0, zones);
            }
        });
    }

    pub fn meta(&self) -> JsValue {
        to_js(&json::meta(&self.0.meta))
    }

    pub fn summary(&self) -> JsValue {
        to_js(&json::summary(&self.0.summary))
    }

    pub fn analysis(&self) -> JsValue {
        to_js(&json::analysis(&self.0.analysis()))
    }

    pub fn channels(&self) -> JsValue {
        to_js(&json::channels(&self.0))
    }

    pub fn events(&self) -> JsValue {
        to_js(&json::events(&self.0))
    }

    /// The rows by column, which cross to JavaScript at once: it makes the objects of the rows
    pub fn frames(&self, options: JsValue) -> Result<JsValue, JsValue> {
        let options = Options::new(options)?.frames(&self.0)?;
        let frames = self.0.frames(&options).map_err(refused)?;
        let columns = frames.columns.iter().map(|(channel, column)| {
            let id = ("id", channel.id().into());
            match column {
                Column::Numbers(values) => {
                    object(&[id, ("values", Float64Array::from(&values[..]).into())])
                }
                Column::States { labels, rows } => {
                    let rows = rows.iter().map(|row| row.map_or(-1, |row| row as i32));
                    let rows: Vec<i32> = rows.collect();
                    object(&[
                        id,
                        ("labels", to_js(labels)),
                        ("rows", Int32Array::from(&rows[..]).into()),
                    ])
                }
            }
        });
        Ok(object(&[
            ("t", Float64Array::from(&frames.t[..]).into()),
            ("columns", columns.collect::<Array>().into()),
        ]))
    }

    pub fn series(&self, id: &str, options: JsValue) -> Result<JsValue, JsValue> {
        let options = Options::new(options)?;
        let options = options.series();
        let series = self.0.series(channel(&self.0, id)?, &options);
        let series = series.map_err(refused)?;
        Ok(object(&[
            ("t", Float64Array::from(&series.t[..]).into()),
            ("values", Float64Array::from(&series.values[..]).into()),
        ]))
    }

    /// Several channels at the same times: `values` by id
    #[wasm_bindgen(js_name = seriesOf)]
    pub fn series_of(&self, ids: Vec<String>, options: JsValue) -> Result<JsValue, JsValue> {
        let options = Options::new(options)?.series();
        let channels = ids.iter().map(|id| channel(&self.0, id));
        let channels = channels.collect::<Result<Vec<_>, _>>()?;
        let set = self.0.series_of(&channels, &options).map_err(refused)?;
        let values = Object::new();
        for (channel, column) in &set.values {
            let column = Float64Array::from(&column[..]);
            let _ = Reflect::set(&values, &channel.id().into(), &column);
        }
        Ok(object(&[
            ("t", Float64Array::from(&set.t[..]).into()),
            ("values", values.into()),
        ]))
    }

    pub fn export(&self, format: &str, options: JsValue) -> Result<Vec<u8>, JsValue> {
        let Some(format) = Format::from_id(format) else {
            return Err(no_format(
                format,
                Format::ALL.iter().map(|format| format.id()),
            ));
        };
        let options = Options::new(options)?;
        let mut to = Export::new(format);
        if format == Format::Csv {
            let frames = options.frames(&self.0)?;
            to.rows = frames.rows(&self.0).map_err(refused)?;
            to.channels = frames.channels;
            to.from = frames.from;
            to.to = frames.to;
        }
        to.name = options.name;
        to.serials = options.serials.unwrap_or(true);
        to.images = options.images.unwrap_or(true);
        to.compact = options.compact.unwrap_or(false);
        self.0.export(to).map_err(js_error)
    }
}

#[wasm_bindgen(js_name = hasTimeZones)]
pub fn has_time_zones() -> bool {
    ZONES.with_borrow(Option::is_some)
}

/// Gives the map of the time zones
#[wasm_bindgen(js_name = setTimeZones)]
pub fn set_time_zones(bytes: Vec<u8>) -> Result<(), JsError> {
    let zones = TimeZones::from_bytes(bytes).map_err(|error| JsError::new(&error))?;
    ZONES.set(Some(zones));
    Ok(())
}

#[wasm_bindgen(js_name = logId)]
pub fn log_id(log: &[u8]) -> String {
    dronerefly_flight_log::log_id(log)
}

#[wasm_bindgen(js_name = readHeader)]
pub fn read_header(refly: &[u8]) -> Result<JsValue, JsValue> {
    let header =
        dronerefly_flight_log::read_header(refly).map_err(|error| js_error(error.into()))?;
    let fields = [
        ("meta", json::meta(&header.meta)),
        ("summary", json::summary(&header.summary)),
    ];
    let fields = fields.map(|(name, value)| (name.to_owned(), value));
    Ok(to_js(&Value::Object(fields.into_iter().collect())))
}
