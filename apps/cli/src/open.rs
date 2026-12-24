//! A log read into a flight: its format found, its keys fetched or read again when it is an
//! encrypted DJI log, its local time found from its takeoff.

use std::fs;
use std::path::Path;

use dronerefly_flight_log::{
    find_local_time, sha256, DjiApi, Error, KeychainProvider, Keychains, KeychainsRequest, Log,
    TimeZones,
};
use dronerefly_model::FlightLog;

use crate::Logs;

/// The flight of a log, or what to tell of why it can't be read
pub(crate) fn flight(path: &Path, logs: &Logs) -> Result<FlightLog, String> {
    let bytes = fs::read(path).map_err(|error| format!("can't be read: {error}"))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let id = sha256(&bytes);
    let log = Log::new(&name, bytes).map_err(|error| error.message)?;
    let requests = log.requests().map_err(|error| error.message)?;
    let keychains = match requests.is_empty() {
        true => None,
        false => Some(keychains(&requests, &id, logs)?),
    };
    let mut flight = log.import(keychains).map_err(|error| error.message)?;
    find_local_time(&mut flight, TimeZones::bundled());
    Ok(flight)
}

/// The keys of an encrypted DJI log: those kept for it, or fetched from DJI with the key given
fn keychains(requests: &[KeychainsRequest], id: &str, logs: &Logs) -> Result<Keychains, String> {
    let kept = logs
        .keychains
        .as_ref()
        .map(|dir| dir.join(format!("{id}.json")));
    if let Some(path) = kept.as_ref().filter(|path| path.exists()) {
        let text = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        return serde_json::from_slice(&text)
            .map_err(|error| format!("{} isn't keys of a log: {error}", path.display()));
    }
    let Some(key) = &logs.dji_api_key else {
        return Err(
            "this log is encrypted: give a key of the DJI developer program, with \
                    --dji-api-key or DJI_API_KEY, to fetch its keys"
                .into(),
        );
    };
    let fetched = pollster::block_on(DjiApi::new(key).fetch(requests))
        .map_err(|error| Error::from(error).message)?;
    if let Some(path) = kept {
        let write = |path: &Path| {
            fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
            fs::write(path, serde_json::to_vec(&fetched)?)
        };
        // The flight is still had: only the next run fetches them again
        if let Err(error) = write(&path) {
            eprintln!(
                "warning: the keys couldn't be kept in {}: {error}",
                path.display()
            );
        }
    }
    Ok(fetched)
}
