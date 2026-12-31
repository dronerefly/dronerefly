//! The pages for people: plain forms, made here, that work without scripts too.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, Request, State};
use axum::handler::Handler;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, MethodRouter};
use axum::Router;
use dronerefly_library::wire::Asked;
use maud::html;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use tower_http::compression::CompressionLayer;

use crate::accounts::{Account, Refusal, Role};
use crate::caller::{cookie, own_origin};
use crate::{app, oauth, secret, Server};

mod account;
mod authorize;
mod entry;
mod libraries;
mod people;
mod server;
mod shell;

pub use shell::Notes;
use shell::{card, Note};

pub fn router() -> Router<Arc<Server>> {
    let library = |show| page(show).merge(form(libraries::change));
    Router::new()
        .route("/", page(home))
        .route("/index.html", page(|_| Ok(go(HOME))))
        .route("/manage", page(manage))
        .route("/setup", page(entry::setup).merge(form(entry::set_up)))
        .route(
            "/setup/library",
            page(entry::first_library).merge(form(entry::make_first)),
        )
        .route("/setup/invite/{library}", page(entry::first_invite))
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
        .route(
            MANAGE_LIBRARIES,
            page(libraries::all).merge(form(libraries::create)),
        )
        .route("/manage/libraries/{library}", library(libraries::members))
        .route(
            "/manage/libraries/{library}/invitations",
            page(libraries::invitations),
        )
        .route(
            "/manage/libraries/{library}/settings",
            page(libraries::settings),
        )
        .route(
            "/manage/people",
            page(people::all).merge(form(people::invited)),
        )
        .route(
            "/manage/people/{account}",
            page(people::one).merge(form(people::change)),
        )
        .route(
            "/manage/server",
            page(server::show).merge(form(server::change)),
        )
        .route("/manage/account", page(account::show))
        .route("/manage/account/password", form(account::password))
        .route("/manage/account/device", form(account::device))
        .route(
            oauth::AUTHORIZE,
            page(authorize::ask).merge(form(authorize::answer)),
        )
        .merge(files())
        .fallback(other.layer(CompressionLayer::new()))
}

/// Where one goes once signed in: the app
const HOME: &str = "/";
pub const MANAGE_LIBRARIES: &str = "/manage/libraries";

fn home(visit: &Visit) -> Shown {
    let Some(app) = &visit.server.app else {
        return Ok(go("/manage"));
    };
    visit.me()?;
    let page = app::page(app, &visit.server.now().name);
    page.map_err(|error| Stop::Failed(format!("the web app: {error}")))
}

/// The first page of what one manages
fn manage(visit: &Visit) -> Shown {
    Ok(go(match visit.me()?.manages {
        true => MANAGE_LIBRARIES,
        false => "/manage/account",
    }))
}

/// What has no page: a file of the app, or nothing
async fn other(State(server): State<Arc<Server>>, request: Request) -> Response {
    let file = match &server.app {
        Some(app) => app::file(app, request).await,
        None => None,
    };
    file.unwrap_or_else(|| Stop::NotThere.answer(&server))
}

/// What the pages are shown with
fn files() -> Router<Arc<Server>> {
    macro_rules! file {
        ($path:literal) => {
            include_bytes!($path).as_slice()
        };
    }
    let own = "no-cache";
    // The fonts of the app: they change with it alone
    let kept = "public, max-age=604800";
    let files = [
        (
            "pages.css",
            "text/css; charset=utf-8",
            own,
            file!("pages.css"),
        ),
        (
            "pages.js",
            "text/javascript; charset=utf-8",
            own,
            file!("pages.js"),
        ),
        (
            "icon.svg",
            "image/svg+xml",
            own,
            file!("../../../app/assets/brand/icon.svg"),
        ),
        (
            "inter.ttf",
            "font/ttf",
            kept,
            file!("../../../../crates/dronerefly-flight-views/assets/fonts/Inter-Variable.ttf"),
        ),
        (
            "geist-mono.ttf",
            "font/ttf",
            kept,
            file!("../../../../crates/dronerefly-flight-views/assets/fonts/GeistMono-Variable.ttf"),
        ),
    ];
    files
        .into_iter()
        .fold(Router::new(), |router, (name, kind, cache, bytes)| {
            let headers = [
                (header::CONTENT_TYPE, kind),
                (header::CACHE_CONTROL, cache),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ];
            let answer = async move || (headers, bytes);
            router.route(&format!("/pages/{name}"), get(answer))
        })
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

impl Stop {
    fn answer(self, server: &Server) -> Response {
        let (status, title, why) = match self {
            Stop::SignIn(next) => return go(&sign_in_then(&next)),
            Stop::NotThere => (
                StatusCode::NOT_FOUND,
                "Page not found",
                "This page doesn't exist or you don't have access.".to_owned(),
            ),
            Stop::Told(why) => (StatusCode::BAD_REQUEST, "Something went wrong", why),
            Stop::Busy(seconds) => (
                StatusCode::TOO_MANY_REQUESTS,
                "Too many attempts",
                wait(seconds),
            ),
            Stop::Failed(why) => {
                eprintln!("{why}");
                let told =
                    "An error occurred on the server. See the server log for details.".to_owned();
                (StatusCode::INTERNAL_SERVER_ERROR, "Server error", told)
            }
        };
        let body = html! {
            p.weak { (why) }
            a.button.wide href=(HOME) { "Go back" }
        };
        (status, card(&server.now().name, title, body)).into_response()
    }
}

fn wait(seconds: u64) -> String {
    format!("Too many attempts. Try again in {seconds} seconds.")
}

fn sign_in_then(next: &str) -> String {
    format!(
        "/sign-in?next={}",
        utf8_percent_encode(next, NON_ALPHANUMERIC)
    )
}

/// Someone signed in
struct Me {
    account: Account,
    /// The key of their session
    key: String,
    /// Whether they manage a library, or all of them
    manages: bool,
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

    fn me(&self) -> Result<Me, Stop> {
        let (account, key) = self
            .known()?
            .ok_or_else(|| Stop::SignIn(self.address.clone()))?;
        let mut roles = self.server.accounts.libraries_of(&account.id)?.into_iter();
        let manages = account.admin || roles.any(|(_, role)| role == Role::Owner);
        Ok(Me {
            account,
            key,
            manages,
        })
    }

    fn admin(&self) -> Result<Me, Stop> {
        let me = self.me()?;
        match me.account.admin {
            true => Ok(me),
            false => Err(Stop::NotThere),
        }
    }

    /// Goes to a page that tells what a form did, or why it didn't
    fn told(&self, me: &Me, to: &str, done: Result<String, Refusal>) -> Shown {
        let done = entry::told(done)?;
        let note = Note {
            done: done.is_ok(),
            text: done.unwrap_or_else(|why| why),
        };
        self.server.notes.leave(&me.key, note);
        Ok(go(to))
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
                let why = "This request came from another address. If the server is behind a \
                           proxy, make sure the proxy forwards the \"Host\" header.";
                return Stop::Told(why.into()).answer(&server);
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
    let server = visit.server.clone();
    let shown = tokio::task::spawn_blocking(move || show(&visit)).await;
    let shown = shown.unwrap_or_else(|error| Err(Stop::Failed(error.to_string())));
    shown.unwrap_or_else(|stop| stop.answer(&server))
}

/// Goes to another page, by a request that sends nothing again
fn go(to: &str) -> Response {
    let to = HeaderValue::from_str(to).unwrap_or(HeaderValue::from_static(HOME));
    let headers = [
        (header::LOCATION, to),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ];
    (StatusCode::SEE_OTHER, headers).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_leads_to_our_pages_only() {
        for next in [
            "/manage/account",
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
