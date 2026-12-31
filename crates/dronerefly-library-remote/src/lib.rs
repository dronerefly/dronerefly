//! Libraries of flights on a server: a [`RemoteLibrary`] is a [`Library`] like one on this computer,
//! whose every call is a request.
//!
//! Outside the browser, its futures block the thread they run on until the server answers.

use std::net::IpAddr;
use std::sync::Arc;

use dronerefly_flight_log::sha256;
use dronerefly_import::{BoxFuture, Source};
use dronerefly_library::wire::{self, Params};
use dronerefly_library::{
    Added, Edit, Equipment, EquipmentKind, FlightDetail, FlightPage, Form, Library, LibraryError,
    LibraryInfo, MapFlights, MapView, NewFlight, Page, PersonCount, Query, Stats, TagCount,
};
use percent_encoding::percent_decode_str;
use serde::de::DeserializeOwned;
use serde::Serialize;
use url::{Host, Url};

pub mod cache;
#[cfg(not(target_arch = "wasm32"))]
mod disk;
mod http;
#[cfg(any(target_arch = "wasm32", test))]
mod page;
mod sign_in;

pub use cache::{Away, KeptLibrary};
use http::{Client, Method, Request, Response};
pub use sign_in::{SigningIn, LONGEST};

type Result<T, E = LibraryError> = std::result::Result<T, E>;

/// The most bytes of an answer: a page of the longest rows, and the file of a flight
const MAX_ANSWER: u64 = 64 << 20;
const MAX_FILE: u64 = 1 << 30;

/// A server, as one of its accounts. Its clones share their connections.
#[derive(Clone)]
pub struct Remote(Arc<Shared>);

struct Shared {
    client: Client,
    /// Ends with a `/`
    base: Url,
    token: Option<String>,
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the token
        f.debug_tuple("Remote")
            .field(&self.0.base.as_str())
            .finish()
    }
}

impl Remote {
    /// The service at the address of its interface. Without HTTPS, only on this computer or its
    /// network.
    pub fn new(address: &str, token: Option<String>) -> Result<Remote> {
        Remote::at(address, token, true)
    }

    /// The service a page came from, for whoever its browser is signed in as: by a cookie, without a
    /// token. The page itself came as safely.
    #[cfg(target_arch = "wasm32")]
    pub fn of_the_page(address: &str) -> Result<Remote> {
        Remote::at(address, None, false)
    }

    fn at(address: &str, token: Option<String>, safely: bool) -> Result<Remote> {
        let wrong = || LibraryError::Other(format!("{address} isn't a valid server address"));
        let mut base = Url::parse(address.trim()).map_err(|_| wrong())?;
        let encrypted = base.scheme() == "https";
        if !encrypted && base.scheme() != "http" || base.host().is_none() {
            return Err(wrong());
        }
        if safely && !encrypted && !is_near(&base) {
            let error = "this server must be reached by https: flights tell where people live";
            return Err(LibraryError::Other(error.into()));
        }
        base.set_query(None);
        base.set_fragment(None);
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        Ok(Remote(Arc::new(Shared {
            client: Client::new(),
            base,
            token,
        })))
    }

    /// The server of an address as people type or paste it: a name alone, a page of the server, or
    /// an invitation to one of its libraries, which is given back
    pub fn find(typed: &str) -> Result<(Remote, Option<String>)> {
        let typed = typed.trim();
        let mut address = match typed.contains("://") {
            true => typed.to_owned(),
            false => format!("https://{typed}"),
        };
        let mut url = Url::parse(&address)
            .map_err(|_| LibraryError::Other(format!("{typed} isn't a valid server address")))?;
        if !typed.contains("://") && is_near(&url) {
            address = format!("http://{typed}");
            url = Url::parse(&address).unwrap_or(url);
        }
        let mut path = url.path_segments().into_iter().flatten();
        let first = path.next().unwrap_or_default();
        let link = path
            .next()
            .filter(|link| first == "invite" && !link.is_empty());
        let invitation = link.map(|link| format!("/invite/{link}"));
        let pages = ["", "invite", "manage", "password", "setup", "sign-in"];
        if pages.contains(&first) {
            url.set_path("/api/");
        }
        Ok((Remote::new(url.as_str(), None)?, invitation))
    }

    /// The address of the interface of the service, the same however it was typed
    pub fn address(&self) -> &str {
        self.0.base.as_str()
    }

    /// The service as people call it: its name on the network
    pub fn host(&self) -> String {
        let url = &self.0.base;
        let host = url.host_str().unwrap_or_default();
        match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        }
    }

    /// A library known from before, without asking for it: `url` is that of its
    /// [`RemoteLibrary::url`]
    pub fn library(&self, id: &str, url: &str) -> Result<RemoteLibrary> {
        Ok(RemoteLibrary {
            remote: self.clone(),
            url: self.join(url)?,
            id: id.to_owned(),
        })
    }

    /// Whether what is sent can't be read on the way
    pub fn is_encrypted(&self) -> bool {
        self.0.base.scheme() == "https"
    }

    /// What the service says of itself, signed in or not
    pub async fn service(&self) -> Result<wire::Service> {
        self.get(self.0.base.clone()).await
    }

    /// The same service, for the account of this token
    pub fn with_token(&self, token: Option<String>) -> Remote {
        Remote(Arc::new(Shared {
            client: self.0.client.clone(),
            base: self.0.base.clone(),
            token,
        }))
    }

    /// To be kept in the keychain of the system, or by the browser for the page alone
    pub fn token(&self) -> Option<&str> {
        self.0.token.as_deref()
    }

    /// Who is signed in, and the libraries they can open
    pub async fn libraries(&self) -> Result<Offered> {
        let answer = self.offered().await?;
        // Opened in the browser: a page of this service and nothing else
        let page = |page: Option<String>| {
            let page = page.and_then(|page| self.own(&page).ok());
            page.map(String::from)
        };
        let libraries = answer.libraries.into_iter().map(|entry| {
            Ok(OfferedLibrary {
                library: RemoteLibrary {
                    remote: self.clone(),
                    url: self.join(&entry.url)?,
                    id: entry.info.id.clone(),
                },
                info: entry.info,
                manage: page(entry.manage),
            })
        });
        let libraries = libraries.collect::<Result<_>>()?;
        let (account, account_page) = match answer.account {
            Some(person) => (Some(person.name), page(person.page)),
            None => (None, None),
        };
        Ok(Offered {
            account,
            account_page,
            manage: page(answer.manage),
            libraries,
        })
    }

    async fn offered(&self) -> Result<wire::Libraries> {
        self.get(self.join("libraries")?).await
    }

    /// Signs this device out: its token opens nothing any more
    pub async fn sign_out(&self) -> Result<()> {
        let revoke = self.service().await?.oauth.and_then(|oauth| oauth.revoke);
        let (Some(revoke), Some(token)) = (revoke, self.token()) else {
            return Ok(());
        };
        let url = self.own(&revoke)?;
        self.post_form(url, &[("token", token)]).await.map(|_| ())
    }

    /// Sends a form, as OAuth asks
    async fn post_form(&self, url: Url, fields: &[(&str, &str)]) -> Result<Response> {
        // Gone before the wait: it can't be shared between threads
        let form = {
            let mut form = url::form_urlencoded::Serializer::new(String::new());
            form.extend_pairs(fields).finish()
        };
        let body = ("application/x-www-form-urlencoded".into(), form.into());
        self.send(Method::Post, url, Some(body), MAX_ANSWER).await
    }

    fn is_ours(&self, url: &Url) -> bool {
        url.origin() == self.0.base.origin()
    }

    /// An address that must be of this service
    fn own(&self, path: &str) -> Result<Url> {
        let url = self.join(path)?;
        match self.is_ours(&url) {
            true => Ok(url),
            false => Err(LibraryError::Other(format!("{url} is of another server"))),
        }
    }

    fn join(&self, path: &str) -> Result<Url> {
        let url = self.0.base.join(path);
        url.map_err(|_| LibraryError::Other(format!("{path} isn't an address")))
    }

    async fn send(
        &self,
        method: Method,
        url: Url,
        body: Option<(String, Vec<u8>)>,
        limit: u64,
    ) -> Result<Response> {
        // The token is for this service alone, whatever addresses it gives
        let ours = self.is_ours(&url);
        let answer = self.0.client.send(Request {
            method,
            url: url.into(),
            token: self.0.token.clone().filter(|_| ours),
            body,
            limit,
        });
        let answer = answer.await?;
        match answer.status {
            200..=299 => Ok(answer),
            status => Err(wire::read_error(status, answer.retry_after, &answer.bytes)),
        }
    }

    async fn get<T: DeserializeOwned>(&self, url: Url) -> Result<T> {
        read(&self.send(Method::Get, url, None, MAX_ANSWER).await?)
    }
}

fn read<T: DeserializeOwned>(answer: &Response) -> Result<T> {
    serde_json::from_slice(&answer.bytes).map_err(|error| {
        LibraryError::Other(format!("unexpected response from the server: {error}"))
    })
}

fn json(value: &impl Serialize) -> Result<(String, Vec<u8>)> {
    let bytes = serde_json::to_vec(value);
    let bytes = bytes.map_err(|error| LibraryError::Other(error.to_string()))?;
    Ok(("application/json".into(), bytes))
}

/// Whether a host is this computer, or one of its network
fn is_near(url: &Url) -> bool {
    let near = |ip: IpAddr| match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    };
    match url.host() {
        Some(Host::Ipv4(ip)) => near(ip.into()),
        Some(Host::Ipv6(ip)) => near(ip.into()),
        Some(Host::Domain(name)) => {
            name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local")
        }
        None => false,
    }
}

/// What a service offers to an account
#[derive(Debug, Clone)]
pub struct Offered {
    /// Its name
    pub account: Option<String>,
    /// Where they change their password, and see their devices
    pub account_page: Option<String>,
    /// Where they make libraries, when they may
    pub manage: Option<String>,
    pub libraries: Vec<OfferedLibrary>,
}

#[derive(Debug, Clone)]
pub struct OfferedLibrary {
    pub library: RemoteLibrary,
    /// What is known of it now
    pub info: LibraryInfo,
    /// The page where its members are managed, for those who may
    pub manage: Option<String>,
}

/// A library of a [`Remote`]
#[derive(Debug, Clone)]
pub struct RemoteLibrary {
    remote: Remote,
    url: Url,
    id: String,
}

impl RemoteLibrary {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Its address, for [`Remote::library`]
    pub fn url(&self) -> &str {
        self.url.as_str()
    }

    /// An address in the library, each part of its path written whole
    fn at(&self, path: &[&str]) -> Result<Url> {
        let mut url = self.url.clone();
        match url.path_segments_mut() {
            Ok(mut parts) => parts.pop_if_empty().extend(path),
            Err(()) => return Err(LibraryError::Other(format!("{} has no path", self.url))),
        };
        Ok(url)
    }

    fn asking(&self, path: &[&str], params: Params) -> Result<Url> {
        let mut url = self.at(path)?;
        url.set_query(Some(&params.encode()));
        Ok(url)
    }

    /// A change, whose answer has nothing to read
    async fn change(&self, method: Method, path: &[&str], body: &impl Serialize) -> Result<()> {
        let (url, body) = (self.at(path)?, json(body)?);
        let answer = self.remote.send(method, url, Some(body), MAX_ANSWER).await;
        answer.map(|_| ())
    }

    async fn of_ids(&self, method: Method, path: &[&str], ids: &[String]) -> Result<()> {
        let ids = wire::Ids { ids: ids.to_vec() };
        self.change(method, path, &ids).await
    }

    async fn send_flight(&self, flight: NewFlight) -> Result<Added> {
        let url = self.at(&["flights"])?;
        let body = Some(form(flight)?);
        let answer = self.remote.send(Method::Post, url, body, MAX_ANSWER).await;
        read::<wire::AddedFlight>(&answer?).map(Added::from)
    }

    async fn file(&self, id: &str, form: Form) -> Result<Source> {
        let mut url = self.at(&["flights", id, "content"])?;
        url.set_query(Some(&format!("form={}", wire::word(&form))));
        let answer = self.remote.send(Method::Get, url, None, MAX_FILE).await?;
        let name = answer.disposition.as_deref().and_then(file_name);
        Ok(Source {
            name: name.unwrap_or_else(|| id.to_owned()),
            bytes: answer.bytes,
        })
    }
}

impl Library for RemoteLibrary {
    fn info(&self) -> BoxFuture<'_, Result<LibraryInfo>> {
        Box::pin(async {
            let entries = self.remote.offered().await?.libraries;
            let entry = entries.into_iter().find(|entry| entry.info.id == self.id);
            if let Some(entry) = entry {
                return Ok(entry.info);
            }
            // It isn't there when it doesn't open either: it tells which
            let _: wire::Tags = self.remote.get(self.at(&["tags"])?).await?;
            Err(LibraryError::Unavailable("the library isn't open".into()))
        })
    }

    fn flights<'a>(
        &'a self,
        query: &'a Query,
        page: &'a Page,
    ) -> BoxFuture<'a, Result<FlightPage>> {
        Box::pin(async {
            let params = Params::default().query(query).page(page);
            self.remote.get(self.asking(&["flights"], params)?).await
        })
    }

    fn detail<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<FlightDetail>> {
        Box::pin(async move { self.remote.get(self.at(&["flights", id])?).await })
    }

    fn content<'a>(&'a self, id: &'a str, form: Form) -> BoxFuture<'a, Result<Source>> {
        Box::pin(self.file(id, form))
    }

    fn tags(&self) -> BoxFuture<'_, Result<Vec<TagCount>>> {
        Box::pin(async {
            let answer: wire::Tags = self.remote.get(self.at(&["tags"])?).await?;
            Ok(answer.tags)
        })
    }

    fn people(&self) -> BoxFuture<'_, Result<Vec<PersonCount>>> {
        Box::pin(async {
            let answer: wire::People = self.remote.get(self.at(&["people"])?).await?;
            Ok(answer.people)
        })
    }

    fn stats<'a>(&'a self, query: &'a Query) -> BoxFuture<'a, Result<Stats>> {
        Box::pin(async {
            let params = Params::default().query(query);
            self.remote.get(self.asking(&["stats"], params)?).await
        })
    }

    fn map<'a>(&'a self, query: &'a Query, view: MapView) -> BoxFuture<'a, Result<MapFlights>> {
        Box::pin(async move {
            let params = Params::default().query(query).view(&view);
            self.remote.get(self.asking(&["map"], params)?).await
        })
    }

    fn add(&self, flight: NewFlight) -> BoxFuture<'_, Result<Added>> {
        Box::pin(self.send_flight(flight))
    }

    fn edit<'a>(&'a self, ids: &'a [String], edit: &'a Edit) -> BoxFuture<'a, Result<()>> {
        Box::pin(async {
            let change = wire::Change {
                ids: ids.to_vec(),
                edit: edit.clone(),
            };
            self.change(Method::Patch, &["flights"], &change).await
        })
    }

    fn delete<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.of_ids(Method::Delete, &["flights"], ids))
    }

    fn restore<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.of_ids(Method::Post, &["trash", "restore"], ids))
    }

    fn purge<'a>(&'a self, ids: &'a [String]) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.of_ids(Method::Post, &["trash", "purge"], ids))
    }

    fn equipment(&self) -> BoxFuture<'_, Result<Vec<Equipment>>> {
        Box::pin(async {
            let answer: wire::AllEquipment = self.remote.get(self.at(&["equipment"])?).await?;
            Ok(answer.equipment)
        })
    }

    fn name_equipment<'a>(
        &'a self,
        kind: EquipmentKind,
        serial: &'a str,
        name: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let name = wire::EquipmentName {
                name: name.map(str::to_owned),
            };
            let path = ["equipment", &wire::word(&kind), serial];
            self.change(Method::Put, &path, &name).await
        })
    }
}

/// A flight as a form of two parts, what is said of it and its file
fn form(flight: NewFlight) -> Result<(String, Vec<u8>)> {
    let (said, file) = wire::Said::of(flight);
    let (_, said) = json(&said)?;
    // No file has its own hash in it
    let boundary = format!("dronerefly-{}", &sha256(&file.bytes)[..32]);
    // As browsers write it
    let name = file.name.replace('"', "%22");
    let name = name.replace('\r', "%0D").replace('\n', "%0A");
    let (said_part, file_part) = (wire::SAID_PART, wire::FILE_PART);

    let mut body = Vec::with_capacity(file.bytes.len() + said.len() + 512);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{said_part}\"\r\n\
             Content-Type: application/json\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&said);
    body.extend_from_slice(
        format!(
            "\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"{file_part}\"; \
             filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&file.bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Ok((format!("multipart/form-data; boundary={boundary}"), body))
}

/// The name of a file, from the header that tells it. Never a path: the server chose it.
fn file_name(disposition: &str) -> Option<String> {
    let (_, name) = disposition.split_once("filename*=UTF-8''")?;
    let name = name.split(';').next()?;
    let name = percent_decode_str(name).decode_utf8().ok()?;
    let name = name.rsplit(['/', '\\']).next()?.trim();
    let usable = !name.is_empty() && name != "." && name != ".." && !name.contains('\0');
    usable.then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flights_go_through_https_but_on_the_network_of_this_computer() {
        for address in [
            "https://flights.example.com",
            "http://localhost:8080/api",
            "http://127.0.0.1:8080",
            "http://192.168.1.4",
            "http://[::1]:8080",
            "http://nas.local",
        ] {
            assert!(Remote::new(address, None).is_ok(), "{address}");
        }
        for address in [
            "http://flights.example.com",
            "http://8.8.8.8",
            "http://localhost.example.com",
            "ftp://localhost",
            "flights",
            "",
        ] {
            assert!(Remote::new(address, None).is_err(), "{address}");
        }
    }

    #[test]
    fn a_server_is_found_from_what_is_typed_or_pasted() {
        for (typed, address, invitation) in [
            (
                "flights.example.com",
                "https://flights.example.com/api/",
                None,
            ),
            (
                " https://flights.example.com/ ",
                "https://flights.example.com/api/",
                None,
            ),
            (
                "flights.example.com:8443/manage/libraries/ab",
                "https://flights.example.com:8443/api/",
                None,
            ),
            ("localhost:8080", "http://localhost:8080/api/", None),
            ("192.168.1.4:8080", "http://192.168.1.4:8080/api/", None),
            (
                "https://flights.example.com/invite/a_B-1",
                "https://flights.example.com/api/",
                Some("/invite/a_B-1"),
            ),
            (
                "https://example.com/flights/v1",
                "https://example.com/flights/v1/",
                None,
            ),
        ] {
            let (remote, link) = Remote::find(typed).unwrap();
            assert_eq!(
                (remote.address(), link.as_deref()),
                (address, invitation),
                "{typed}"
            );
        }
        for wrong in ["", "a b", "http://flights.example.com", "file:///etc"] {
            assert!(Remote::find(wrong).is_err(), "{wrong}");
        }
        assert_eq!(
            Remote::find("localhost:8080").unwrap().0.host(),
            "localhost:8080"
        );
    }

    #[test]
    fn an_id_stays_in_its_library() {
        let remote = Remote::new("https://example.com/api?a=b", None).unwrap();
        let library = RemoteLibrary {
            url: remote.join("libraries/club").unwrap(),
            remote,
            id: "club".into(),
        };
        let url = library.at(&["flights", "../../a?b#c d"]).unwrap();
        let expected = "https://example.com/api/libraries/club/flights/..%2F..%2Fa%3Fb%23c%20d";
        assert_eq!(url.as_str(), expected);
    }

    #[test]
    fn a_file_name_is_never_a_path() {
        let named = |name: &str| file_name(&format!("attachment; filename*=UTF-8''{name}"));
        assert_eq!(named("For%C3%AAt.txt").as_deref(), Some("Forêt.txt"));
        assert_eq!(named("..%2F..%2Fetc%2Fpasswd").as_deref(), Some("passwd"));
        assert_eq!(named("C%3A%5Ca.txt").as_deref(), Some("a.txt"));
        assert_eq!(named(".."), None);
        assert_eq!(file_name("inline"), None);
    }
}
