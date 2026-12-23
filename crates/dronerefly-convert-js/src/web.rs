//! What `js/convert.js` calls: see there for the order.

use std::cell::RefCell;

use dronerefly_convert::{
    find_local_time, json, needs_local_time, Error, ErrorCode, Export, Format, TimeZones,
};
use dronerefly_model::FlightLog;
use serde::Serialize;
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

/// An `Error` with its code
fn js_error(error: Error) -> JsValue {
    let js = js_sys::Error::new(&error.message);
    let _ = js_sys::Reflect::set(&js, &"code".into(), &error.code.id().into());
    js.into()
}

#[wasm_bindgen]
pub struct Log(dronerefly_convert::Log);

#[wasm_bindgen]
impl Log {
    #[wasm_bindgen(constructor)]
    pub fn new(name: &str, bytes: Vec<u8>) -> Result<Log, JsValue> {
        dronerefly_convert::Log::new(name, bytes)
            .map(Log)
            .map_err(js_error)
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
        self.0.import(keychains).map(Flight).map_err(js_error)
    }
}

#[wasm_bindgen]
pub struct Flight(FlightLog);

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

    pub fn refly(&self) -> Result<Vec<u8>, JsValue> {
        dronerefly_parquet::write(&self.0).map_err(|error| js_error(error.into()))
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

#[wasm_bindgen(js_name = exportFlight)]
pub fn export_flight(
    refly: &[u8],
    format: &str,
    name: Option<String>,
    serials: bool,
    images: bool,
) -> Result<Vec<u8>, JsValue> {
    let Some(format) = Format::from_id(format) else {
        let message = format!("no format `{format}`");
        return Err(js_error(Error::new(ErrorCode::UnknownFormat, message)));
    };
    let export = Export {
        name,
        serials,
        images,
        ..Export::new(format)
    };
    dronerefly_convert::export_file(refly, &export).map_err(js_error)
}

#[wasm_bindgen(js_name = readHeader)]
pub fn read_header(refly: &[u8]) -> Result<JsValue, JsValue> {
    let header = dronerefly_parquet::read_header(refly).map_err(|error| js_error(error.into()))?;
    let fields = [
        ("meta", json::meta(&header.meta)),
        ("summary", json::summary(&header.summary)),
    ];
    let fields = fields.map(|(name, value)| (name.to_owned(), value));
    Ok(to_js(&Value::Object(fields.into_iter().collect())))
}
