//! What a call answers: JSON, a file or an error.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use dronerefly_flight_log::Source;
use dronerefly_library::{wire, LibraryError};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::Serialize;

pub type Answer = Result<Response, Failure>;

pub struct Failure(pub LibraryError);

impl From<LibraryError> for Failure {
    fn from(error: LibraryError) -> Self {
        Failure(error)
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let (status, body) = wire::write_error(&self.0);
        if matches!(status, 500 | 503) {
            eprintln!("{}", self.0);
        }
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut response = json(status, &body);
        if let LibraryError::Wait(seconds) = self.0 {
            let headers = response.headers_mut();
            headers.insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        if status == StatusCode::UNAUTHORIZED {
            let headers = response.headers_mut();
            headers.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        response
    }
}

pub fn json(status: StatusCode, value: &impl Serialize) -> Response {
    match serde_json::to_vec(value) {
        Ok(body) => {
            let kind = [
                (header::CONTENT_TYPE, "application/json"),
                // Of one account: no proxy may keep it for another
                (header::CACHE_CONTROL, "private, no-cache"),
            ];
            (status, kind, body).into_response()
        }
        Err(error) => {
            eprintln!("{error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub fn file(source: Source) -> Response {
    let name = utf8_percent_encode(&source.name, NON_ALPHANUMERIC);
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
        // Never shown as a page of this address
        (
            header::CONTENT_DISPOSITION,
            format!("attachment; filename*=UTF-8''{name}"),
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        (header::CACHE_CONTROL, "private, no-cache".to_owned()),
    ];
    (headers, source.bytes).into_response()
}
