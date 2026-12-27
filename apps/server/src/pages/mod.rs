//! The pages for people: plain forms, made here, that work without scripts.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, MethodRouter};
use axum::Router;
use dronerefly_library::wire::Asked;
use maud::{html, Html, DOCTYPE};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};

use crate::accounts::{Account, Refusal};
use crate::caller::{cookie, own_origin};
use crate::{oauth, secret, Server};

mod account;
mod admin;
mod authorize;
mod entry;

const CSS: &str = include_str!("pages.css");

pub fn router() -> Router<Arc<Server>> {
    Router::new()
        .route("/", page(|_| Ok(go("/account"))))
        .route("/setup", page(entry::setup).merge(form(entry::set_up)))
        .route(
            "/sign-in",
            page(entry::sign_in).merge(form(entry::signed_in)),
        )
        .route("/sign-out", form(account::sign_out))
        .route(
            "/invite/{token}",
            page(entry::invite).merge(form(entry::accept)),
        )
        .route(
            "/password/{token}",
            page(entry::password).merge(form(entry::choose)),
        )
        .route("/account", page(account::show))
        .route("/account/password", form(account::password))
        .route("/account/device", form(account::device))
        .route("/admin", page(admin::show))
        .route("/admin/create", form(admin::create))
        .route("/admin/account", form(admin::account))
        .route(
            "/admin/library/{library}",
            page(admin::library).merge(form(admin::change)),
        )
        .route(
            oauth::AUTHORIZE,
            page(authorize::ask).merge(form(authorize::answer)),
        )
        .route("/pages.css", get(css))
        .fallback(async || Stop::NotThere)
}

async fn css() -> impl IntoResponse {
    let headers = [
        (header::CONTENT_TYPE, "text/css; charset=utf-8"),
        (header::CACHE_CONTROL, "no-cache"),
    ];
    (headers, CSS)
}

/// Why a page isn't shown
enum Stop {
    /// Sign in first, then come back to this address
    SignIn(String),
    /// Neither what isn't there, nor what isn't for them
    NotThere,
    Told(String),
    Busy(u64),
    Failed(String),
}

impl From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Told(why) => Stop::Told(why),
            Refusal::Failed(why) => Stop::Failed(why),
        }
    }
}

type Shown = Result<Response, Stop>;

impl IntoResponse for Stop {
    fn into_response(self) -> Response {
        let (status, title, why) = match self {
            Stop::SignIn(next) => return go(&sign_in_then(&next)),
            Stop::NotThere => (
                StatusCode::NOT_FOUND,
                "Nothing here",
                "This page isn't there, or isn't for you.".to_owned(),
            ),
            Stop::Told(why) => (StatusCode::BAD_REQUEST, "This can't be done", why),
            Stop::Busy(seconds) => (StatusCode::TOO_MANY_REQUESTS, "Not yet", wait(seconds)),
            Stop::Failed(why) => {
                eprintln!("{why}");
                let told = "The server has a problem. Its log tells which.".to_owned();
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Something is wrong",
                    told,
                )
            }
        };
        let body = html! {
            p { (why) }
            p { a href="/account" { "Your account" } }
        };
        (status, show(title, None, body)).into_response()
    }
}

fn wait(seconds: u64) -> String {
    format!("Too many attempts: try again in {seconds} s.")
}

fn sign_in_then(next: &str) -> String {
    format!(
        "/sign-in?next={}",
        utf8_percent_encode(next, NON_ALPHANUMERIC)
    )
}

/// A request of a browser
struct Visit {
    server: Arc<Server>,
    headers: HeaderMap,
    path: BTreeMap<String, String>,
    query: Asked,
    form: Asked,
    /// Path and query
    address: String,
}

impl Visit {
    /// A field of the form sent
    fn field(&self, name: &str) -> &str {
        self.form.get(name).unwrap_or_default()
    }

    fn part(&self, name: &str) -> &str {
        self.path.get(name).map(String::as_str).unwrap_or_default()
    }

    /// The address of the server, as the browser that sent a form knows it
    fn origin(&self) -> &str {
        own_origin(&self.headers).unwrap_or_default()
    }

    /// Who is signed in, and the key of their session
    fn known(&self) -> Result<Option<(Account, String)>, Stop> {
        match cookie(&self.headers) {
            Some(token) => Ok(self.server.accounts.of_token(token)?),
            None => Ok(None),
        }
    }

    fn me(&self) -> Result<(Account, String), Stop> {
        self.known()?
            .ok_or_else(|| Stop::SignIn(self.address.clone()))
    }

    /// Checks a password, unless too many were tried for this name
    fn check(&self, name: &str, password: &str) -> Result<Option<Account>, Stop> {
        let found = self.server.accounts.by_name(name)?;
        let checked = self.server.attempts.check(name, || match found {
            Some((account, hash)) => secret::is_password(password, &hash).then_some(account),
            None => {
                // As long as for a name that is there
                secret::hash_password(password);
                None
            }
        });
        checked.map_err(Stop::Busy)
    }
}

/// Where a form goes after it is done: a page of ours only
fn local(next: &str) -> Option<&str> {
    // Browsers read `\` as `/`, and leave out the control characters
    let odd = next.contains(|c: char| c == '\\' || c.is_control());
    (next.starts_with('/') && !next.starts_with("//") && !odd).then_some(next)
}

/// A page, shown by a function that may hold its thread
fn page(show: fn(&Visit) -> Shown) -> MethodRouter<Arc<Server>> {
    get(
        async move |State(server): State<Arc<Server>>,
                    path: Path<BTreeMap<String, String>>,
                    query: RawQuery,
                    uri: Uri,
                    headers: HeaderMap| {
            serve(show, visit(server, path, query, uri, headers, Bytes::new())).await
        },
    )
}

/// What a form does. Only our own pages may send one: a cookie goes with what any page sends.
fn form(done: fn(&Visit) -> Shown) -> MethodRouter<Arc<Server>> {
    axum::routing::post(
        async move |State(server): State<Arc<Server>>,
                    path: Path<BTreeMap<String, String>>,
                    query: RawQuery,
                    uri: Uri,
                    headers: HeaderMap,
                    body: Bytes| {
            if own_origin(&headers).is_none() {
                let why = "This form comes from another address. Behind a proxy, the server must \
                           be given the \"Host\" the browser asked for.";
                return Stop::Told(why.into()).into_response();
            }
            serve(done, visit(server, path, query, uri, headers, body)).await
        },
    )
}

fn visit(
    server: Arc<Server>,
    Path(path): Path<BTreeMap<String, String>>,
    RawQuery(query): RawQuery,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Visit {
    Visit {
        server,
        headers,
        path,
        query: Asked::of(query.as_deref().unwrap_or_default()),
        form: Asked::of(&String::from_utf8_lossy(&body)),
        address: uri
            .path_and_query()
            .map(ToString::to_string)
            .unwrap_or_default(),
    }
}

async fn serve(show: fn(&Visit) -> Shown, visit: Visit) -> Response {
    let shown = tokio::task::spawn_blocking(move || show(&visit)).await;
    let shown = shown.unwrap_or_else(|error| Err(Stop::Failed(error.to_string())));
    shown.into_response()
}

/// Goes to another page, by a request that sends nothing again
fn go(to: &str) -> Response {
    let to = HeaderValue::from_str(to).unwrap_or(HeaderValue::from_static("/account"));
    let headers = [
        (header::LOCATION, to),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ];
    (StatusCode::SEE_OTHER, headers).into_response()
}

fn show(title: &str, me: Option<&Account>, body: Html) -> Response {
    show_to(title, me, body, "")
}

/// Shows a page whose form may lead to another address
fn show_to(title: &str, me: Option<&Account>, body: Html, address: &str) -> Response {
    let page = html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                title { (title) }
                link rel="stylesheet" href="/pages.css";
            }
            body {
                @if let Some(me) = me {
                    header {
                        nav {
                            a href="/account" { (me.name) }
                            a href="/admin" { "Libraries" }
                        }
                        form method="post" action="/sign-out" {
                            button.plain { "Sign out" }
                        }
                    }
                }
                main {
                    h1 { (title) }
                    (body)
                }
            }
        }
    };
    // No script, nothing of another address, and in no frame of another page
    let policy = format!(
        "default-src 'none'; style-src 'self'; form-action 'self' {address}; \
         frame-ancestors 'none'; base-uri 'none'"
    );
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned()),
        (header::CONTENT_SECURITY_POLICY, policy),
        // The addresses of links hold their token
        (header::REFERRER_POLICY, "same-origin".to_owned()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        (header::CACHE_CONTROL, "no-store".to_owned()),
    ];
    (headers, page.into_string()).into_response()
}

/// What went wrong with a form, over it
fn problem(why: Option<&str>) -> Html {
    html! {
        @if let Some(why) = why {
            p.problem role="alert" { (why) }
        }
    }
}

fn day(at: jiff::Timestamp) -> String {
    at.strftime("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_leads_to_our_pages_only() {
        for next in [
            "/account",
            "/oauth/authorize?a=b&redirect_uri=http%3A%2F%2F127.0.0.1",
        ] {
            assert_eq!(local(next), Some(next));
        }
        for next in [
            "",
            "account",
            "//evil.com",
            "/\\evil.com",
            "/\t/evil.com",
            "https://evil.com",
        ] {
            assert_eq!(local(next), None, "{next}");
        }
    }
}
