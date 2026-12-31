//! The web app on the address of the server, for those who are signed in: its page, its files, and the
//! keychains of the logs it opens by itself.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use maud::html;
use tower_http::services::ServeDir;

use crate::answer::Failure;
use crate::caller::SignedIn;
use crate::{secret, Server, BASE};

/// Where the app asks for keychains, as on its own site
const KEYCHAINS: &str = "/dji-api/keychains";

/// A request holds a few hundred bytes per stretch of the flight: far under this
const MAX_KEYCHAINS: usize = 1 << 20;

pub fn router() -> Router<Arc<Server>> {
    let relay = post(keychains).layer(DefaultBodyLimit::max(MAX_KEYCHAINS));
    Router::new().route(KEYCHAINS, relay)
}

/// The page of the app, which it knows its server by: see `platform/own_server.rs` of the app,
/// and `servers/page.rs` of the next one
pub fn page(app: &Path, name: &str) -> std::io::Result<Response> {
    let page = std::fs::read_to_string(app.join("index.html"))?;
    let mark = html! { meta name="dronerefly-server" content={ (BASE) "/" } data-name=(name); };
    let nonce = secret::token();
    let page = page
        .replace("<script", &format!("<script nonce=\"{nonce}\""))
        .replacen("<head>", &format!("<head>{}", mark.into_string()), 1);
    // The maps, and the logs and the servers one opens, are anywhere: only the code is ours. The app
    // makes its workers itself.
    let policy = format!(
        "default-src 'none'; script-src 'self' 'wasm-unsafe-eval' 'nonce-{nonce}'; \
         worker-src 'self' blob:; manifest-src 'self'; \
         style-src 'self' 'unsafe-inline'; font-src 'self' data:; \
         img-src 'self' https: http: data: blob:; connect-src 'self' https: http: data: blob:; \
         form-action 'none'; frame-ancestors 'none'; base-uri 'none'"
    );
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned()),
        (header::CONTENT_SECURITY_POLICY, policy),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        (header::CACHE_CONTROL, "no-store".to_owned()),
    ];
    Ok((headers, page).into_response())
}

/// A file of the app, if there is one at this address
pub async fn file(app: &Path, request: Request) -> Option<Response> {
    let reads = request.method() == Method::GET || request.method() == Method::HEAD;
    if !reads {
        return None;
    }
    let cache = match is_named_after_its_content(request.uri().path()) {
        true => "public, max-age=31536000, immutable",
        false => "no-cache",
    };
    // Compressed beside, in the Docker image
    let mut folder = ServeDir::new(app)
        .append_index_html_on_directories(false)
        .precompressed_br()
        .precompressed_gzip();
    let answer = folder.try_call(request).await.ok()?;
    if answer.status() == StatusCode::NOT_FOUND {
        return None;
    }
    let mut answer = answer.map(Body::new);
    let headers = answer.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    let nosniff = HeaderValue::from_static("nosniff");
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, nosniff);
    Some(answer)
}

/// Whether the build gave a file, or its folder, a name that changes with it:
/// "dronerefly-app-2100263341a6de77_bg.wasm", "nsh.f2b8b31ff0.wasm"
fn is_named_after_its_content(path: &str) -> bool {
    let is_hash =
        |hash: &str, length| hash.len() == length && hash.bytes().all(|b| b.is_ascii_hexdigit());
    let after_a_dash = |part: &str| {
        let end = part.rsplit_once('-').map(|(_, end)| end);
        end.is_some_and(|end| is_hash(end.split(['_', '.']).next().unwrap_or_default(), 16))
    };
    path.split('/')
        .any(|part| after_a_dash(part) || part.split('.').skip(1).any(|part| is_hash(part, 10)))
}

/// Forwards to DJI, which refuses the pages of other sites, with the key of the server. The app tells
/// an empty answer from DJI's own.
async fn keychains(
    State(server): State<Arc<Server>>,
    SignedIn(_): SignedIn,
    body: Bytes,
) -> Result<Response, Failure> {
    let now = server.now();
    let Some(key) = now.key().map(str::to_owned) else {
        return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response());
    };
    let address = server.dji_api.clone();
    let asked = crate::api::blocking(move || Ok(ask_dji(&address, &key, &body))).await?;
    let kind = [
        (header::CONTENT_TYPE, "application/json"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    Ok(match asked {
        Ok((status, answer)) => (status, kind, answer).into_response(),
        Err(error) => {
            eprintln!("couldn't reach the DJI API: {error}");
            StatusCode::BAD_GATEWAY.into_response()
        }
    })
}

fn ask_dji(address: &str, key: &str, body: &[u8]) -> Result<(StatusCode, Vec<u8>), ureq::Error> {
    let mut answer = ureq::post(address)
        .config()
        .http_status_as_error(false)
        // The key goes to this address only
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .header("Content-Type", "application/json")
        .header("Api-Key", key)
        .send(body)?;
    let status = answer.status();
    if status.is_redirection() {
        return Ok((StatusCode::BAD_GATEWAY, Vec::new()));
    }
    let mut bytes = Vec::new();
    let mut reader = answer.body_mut().as_reader().take(16 << 20);
    reader.read_to_end(&mut bytes)?;
    Ok((status, bytes))
}

#[cfg(test)]
mod tests {
    use super::is_named_after_its_content;

    #[test]
    fn files_that_never_change_are_told_by_their_names() {
        for kept in [
            "/dronerefly-app-2100263341a6de77_bg.wasm",
            "/dronerefly-app-33c807f310f83860.js",
            "/snippets/dronerefly-app-4a3427882d1b4d96/js/tiles.js",
            "/nsh.f2b8b31ff0.wasm",
            "/browser.bda84172ce/bootstrap.js",
        ] {
            assert!(is_named_after_its_content(kept), "{kept}");
        }
        for asked in ["/icon.svg", "/signed-in.html", "/examples/dji-mini.refly"] {
            assert!(!is_named_after_its_content(asked), "{asked}");
        }
    }
}
