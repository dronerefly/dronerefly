//! The calls of the remote interface: see [`dronerefly_library::wire`]. Each is one of [`Library`],
//! made as the account that asks: it is the library that checks what they can do.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::multipart::{Field, MultipartError};
use axum::extract::{DefaultBodyLimit, FromRequestParts, Multipart, Path, RawQuery, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::routing::{get, post, put};
use axum::Router;
use dronerefly_flight_log::{Export, ExportFlight, Format, Log, Source};
use dronerefly_library::wire::{self, Asked};
use dronerefly_library::{Added, FlightFile, FlightRow, FlightState, Form, Library, LibraryError};
use dronerefly_library_local::StoredLibrary;
use serde::de::DeserializeOwned;
use serde::Serialize;
use tower_http::compression::predicate::{NotForContentType, Predicate, SizeAbove};
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};

use crate::accounts::Role;
use crate::answer::{file, json, Answer, Failure};
use crate::caller::{refused, Member, SignedIn};
use crate::pages::MANAGE_LIBRARIES;
use crate::receiving::{Received, Receiving};
use crate::{oauth, Server, BASE};

/// The most bytes of a call without a file: a change of many flights
const MAX_CALL: usize = 4 << 20;

pub fn router() -> Router<Arc<Server>> {
    // Its parts are measured as they come: the limit is one of the settings
    let add = post(add).layer(DefaultBodyLimit::disable());
    let flights = get(flights).patch(edit).delete(delete).merge(add);
    let library = Router::new()
        .route("/flights", flights)
        .route("/flights/{id}", get(detail))
        .route("/flights/{id}/content", get(content))
        .route("/tags", get(tags))
        .route("/people", get(people))
        .route("/stats", get(stats))
        .route("/map", get(map))
        .route("/trash/restore", post(restore))
        .route("/trash/purge", post(purge))
        .route("/equipment", get(equipment))
        .route("/equipment/{kind}/{serial}", put(name_equipment));

    // From the web app of another address: a token isn't a cookie, that a page would send without
    // knowing it, and cookies aren't taken from there
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
        .expose_headers([header::CONTENT_DISPOSITION, header::RETRY_AFTER]);
    // The files are compressed already, or encrypted
    let compressed =
        SizeAbove::default().and(NotForContentType::const_new("application/octet-stream"));

    Router::new()
        .route(&format!("{BASE}/"), get(service))
        .route(BASE, get(service))
        .route(&format!("{BASE}/libraries"), get(libraries_of))
        .nest(&format!("{BASE}/libraries/{{library}}"), library)
        .route(&format!("{BASE}/{{*unknown}}"), axum::routing::any(unknown))
        .method_not_allowed_fallback(unknown)
        .route(oauth::TOKEN, post(oauth::token))
        .route(oauth::REVOKE, post(oauth::revoke))
        .layer(DefaultBodyLimit::max(MAX_CALL))
        .layer(CompressionLayer::new().compress_when(compressed))
        .layer(cors)
}

async fn unknown() -> Failure {
    Failure(LibraryError::Unsupported)
}

/// Runs what holds its thread apart from the network. It ends even if the one who asked is gone.
pub async fn blocking<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, LibraryError> + Send + 'static,
) -> Result<T, Failure> {
    match tokio::task::spawn_blocking(call).await {
        Ok(done) => done.map_err(Failure),
        // It panicked: the library is as it was before
        Err(_) => Err(Failure(LibraryError::Stopped)),
    }
}

/// A call of a library, whose answer is JSON
async fn ask<T: Serialize + Send + 'static>(
    library: StoredLibrary,
    call: impl AsyncFnOnce(&StoredLibrary) -> Result<T, LibraryError> + Send + 'static,
) -> Answer {
    let answer = blocking(move || pollster::block_on(call(&library))).await?;
    Ok(json(StatusCode::OK, &answer))
}

/// A change of a library, which answers nothing
async fn change(
    library: StoredLibrary,
    call: impl AsyncFnOnce(&StoredLibrary) -> Result<(), LibraryError> + Send + 'static,
) -> Result<StatusCode, Failure> {
    blocking(move || pollster::block_on(call(&library))).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn asked(RawQuery(query): RawQuery) -> Asked {
    Asked::of(query.as_deref().unwrap_or_default())
}

fn body<T: DeserializeOwned>(body: &Bytes) -> Result<T, LibraryError> {
    serde_json::from_slice(body).map_err(|error| LibraryError::Other(error.to_string()))
}

async fn service(State(server): State<Arc<Server>>) -> Answer {
    let service = wire::Service {
        dronerefly: wire::VERSION.into(),
        name: server.now().name.clone(),
        server: Some(env!("CARGO_PKG_VERSION").into()),
        auth: vec!["oauth".into()],
        oauth: Some(wire::OAuth {
            authorize: oauth::AUTHORIZE.into(),
            token: oauth::TOKEN.into(),
            revoke: Some(oauth::REVOKE.into()),
        }),
    };
    Ok(json(StatusCode::OK, &service))
}

async fn libraries_of(State(server): State<Arc<Server>>, SignedIn(account): SignedIn) -> Answer {
    let answer = blocking(move || {
        let mut libraries = Vec::new();
        for (id, role) in server.accounts.libraries_of(&account.id).map_err(refused)? {
            let info = server
                .library(&id)
                .ok_or_else(|| LibraryError::Unavailable("the library isn't open".into()))
                .map(|library| library.acting_as(account.with(role)))
                .and_then(|library| pollster::block_on(library.info()));
            match info {
                Ok(info) => libraries.push(wire::LibraryEntry {
                    info,
                    url: format!("libraries/{id}"),
                    manage: (account.admin || role == Role::Owner)
                        .then(|| format!("/manage/libraries/{id}")),
                }),
                // The others can still be opened
                Err(error) => eprintln!("library {id}: {error}"),
            }
        }
        libraries.sort_by_key(|library| dronerefly_library::making::fold(&library.info.name));
        let admin = account.admin;
        Ok(wire::Libraries {
            account: Some(wire::Person {
                name: account.name,
                page: Some("/manage/account".into()),
            }),
            manage: admin.then(|| MANAGE_LIBRARIES.into()),
            libraries,
        })
    });
    Ok(json(StatusCode::OK, &answer.await?))
}

async fn flights(Member(library): Member, query: RawQuery) -> Answer {
    let asked = asked(query);
    let (query, page) = (asked.query()?, asked.page()?);
    ask(library, async move |library| {
        let mut page = library.flights(&query, &page).await?;
        page.flights.iter_mut().for_each(tell_files);
        Ok(page)
    })
    .await
}

async fn detail(Member(library): Member, Path((_, id)): Path<(String, String)>) -> Answer {
    ask(library, async move |library| {
        let mut detail = library.detail(&id).await?;
        tell_files(&mut detail.row);
        Ok(detail)
    })
    .await
}

/// A flight that was read can be had as a flight file, made when it is asked: whoever opens it needs
/// no key of an encrypted log
fn tell_files(row: &mut FlightRow) {
    let has = row.files.iter().any(|file| file.form == Form::Refly);
    if row.state == FlightState::Ready && !has {
        row.files.push(FlightFile {
            form: Form::Refly,
            name: None,
            size: None,
            url: None,
        });
    }
}

async fn content(
    State(server): State<Arc<Server>>,
    Member(library): Member,
    Path((_, id)): Path<(String, String)>,
    query: RawQuery,
) -> Answer {
    let form = match asked(query).get("form") {
        None => Form::Log,
        Some(form) => wire::of_word(form).ok_or(LibraryError::Unsupported)?,
    };
    let kept = {
        let (library, id) = (library.clone(), id.clone());
        blocking(move || pollster::block_on(library.content(&id, form))).await
    };
    match kept {
        Err(Failure(LibraryError::Unsupported)) if form == Form::Refly => {
            Ok(file(made(&server, library, id).await?))
        }
        kept => Ok(file(kept?)),
    }
}

/// The flight file made from the log of a flight: the one that is kept, else made and kept
async fn made(server: &Server, library: StoredLibrary, id: String) -> Result<Source, Failure> {
    let (of, at) = (library.clone(), id.clone());
    if let Some(made) = blocking(move || pollster::block_on(of.made(&at))).await? {
        return Ok(made);
    }
    let reading = server.readings.wait(library.log_size(&id)?).await?;
    blocking(move || {
        let _reading = reading;
        // Someone else asked for it meanwhile
        if let Some(made) = pollster::block_on(library.made(&id))? {
            return Ok(made);
        }
        let path = library.made_path(&id)?;
        let made = flight_file(&library, &id)?;
        // It is only slower the next time
        if let Err(error) = pollster::block_on(library.keep_made(&id, &path, &made.bytes)) {
            eprintln!("couldn't save the flight file of {id}: {error}");
        }
        Ok(made)
    })
    .await
}

/// The flight file of a log
fn flight_file(library: &StoredLibrary, id: &str) -> Result<Source, LibraryError> {
    let log = pollster::block_on(library.content(id, Form::Log))?;
    let keychains = library.keychains(id)?;
    let name = match log.name.rsplit_once('.') {
        Some((name, _)) => format!("{name}.refly"),
        None => format!("{}.refly", log.name),
    };
    // Found when it was added: who opens the flight has no need of the map of the time zones
    let utc_offset = pollster::block_on(library.detail(id))?.meta.utc_offset;
    let made = Log::new(&log.name, log.bytes)
        .and_then(|log| log.import(keychains))
        .and_then(|mut flight| {
            flight.meta.utc_offset = flight.meta.utc_offset.or(utc_offset);
            flight.export(Export::new(Format::Refly))
        });
    match made {
        Ok(bytes) => Ok(Source { name, bytes }),
        // It waits for keychains, or is damaged
        Err(_) => Err(LibraryError::Unsupported),
    }
}

async fn tags(Member(library): Member) -> Answer {
    ask(library, async |library| {
        let tags = library.tags().await?;
        Ok(wire::Tags { tags })
    })
    .await
}

async fn people(Member(library): Member) -> Answer {
    ask(library, async |library| {
        let people = library.people().await?;
        Ok(wire::People { people })
    })
    .await
}

async fn stats(Member(library): Member, query: RawQuery) -> Answer {
    let query = asked(query).query()?;
    ask(library, async move |library| {
        let mut stats = library.stats(&query).await?;
        let records = &mut stats.records;
        let records = [
            &mut records.longest,
            &mut records.farthest,
            &mut records.highest,
            &mut records.fastest,
        ];
        records.into_iter().flatten().for_each(tell_files);
        Ok(stats)
    })
    .await
}

async fn map(Member(library): Member, query: RawQuery) -> Answer {
    let asked = asked(query);
    let (query, view) = (asked.query()?, asked.view()?);
    ask(library, async move |library| {
        library.map(&query, view).await
    })
    .await
}

/// Refuses, before it is received, what would be refused after
struct MayAdd(StoredLibrary);

impl FromRequestParts<Arc<Server>> for MayAdd {
    type Rejection = Failure;

    async fn from_request_parts(
        parts: &mut Parts,
        server: &Arc<Server>,
    ) -> Result<Self, Self::Rejection> {
        let Member(library) = Member::from_request_parts(parts, server).await?;
        if !library.can().add {
            return Err(LibraryError::Forbidden.into());
        }
        let max = server.now().max_file;
        if length(&parts.headers) > (max.saturating_add(MAX_CALL)) as u64 {
            return Err(too_large(max));
        }
        Ok(MayAdd(library))
    }
}

fn length(headers: &HeaderMap) -> u64 {
    let length = headers.get(header::CONTENT_LENGTH);
    let length = length.and_then(|length| length.to_str().ok()?.parse().ok());
    length.unwrap_or(0)
}

fn too_large(max: usize) -> Failure {
    let limit = Some(max as u64);
    Failure(LibraryError::TooLarge { limit })
}

async fn add(
    State(server): State<Arc<Server>>,
    MayAdd(library): MayAdd,
    form: Multipart,
) -> Answer {
    let (said, name, log) = received(form, server.now().max_file, &server.incoming).await?;
    let reading = server.readings.wait(log.size).await?;
    let to_make = library.clone();
    let added = blocking(move || {
        // Held to the end of the reading, even if the one who asked is gone
        let _reading = reading;
        let bytes = log.bytes()?;
        drop(log);
        pollster::block_on(library.add(said.with(Source { name, bytes })))
    });
    let added = added.await?;
    let status = match added {
        Added::New(_) => StatusCode::CREATED,
        _ => StatusCode::OK,
    };
    let mut added = wire::AddedFlight::from(added);
    let is_ready = added.flight.state == FlightState::Ready;
    if is_ready
        && !added
            .flight
            .files
            .iter()
            .any(|file| file.form == Form::Refly)
    {
        // For who opens it first, without having the one who adds it wait
        let id = added.flight.id.clone();
        tokio::spawn(async move { made(&server, to_make, id).await.map(|_| ()) });
    }
    tell_files(&mut added.flight);
    Ok(json(status, &added))
}

fn wrong_form(error: MultipartError) -> Failure {
    Failure(LibraryError::Other(error.body_text()))
}

/// A part of a form, refused as soon as it is too large
async fn read(mut part: Field<'_>, max: usize) -> Result<Vec<u8>, Failure> {
    let mut bytes = Vec::new();
    while let Some(chunk) = part.chunk().await.map_err(wrong_form)? {
        if bytes.len() + chunk.len() > max {
            return Err(too_large(max));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// A file on the disk: many may come at once, slowly
async fn receive(
    mut part: Field<'_>,
    max: usize,
    folder: &std::path::Path,
) -> Result<Received, Failure> {
    let mut log = Receiving::start(folder).await?;
    while let Some(chunk) = part.chunk().await.map_err(wrong_form)? {
        if log.size() + chunk.len() as u64 > max as u64 {
            return Err(too_large(max));
        }
        log.write(&chunk).await?;
    }
    Ok(log.end().await?)
}

/// What a form says of a flight, with the name of its log and the log, its parts in any order
async fn received(
    mut form: Multipart,
    max: usize,
    folder: &std::path::Path,
) -> Result<(wire::Said, String, Received), Failure> {
    let (mut said, mut file) = (wire::Said::default(), None);
    while let Some(part) = form.next_field().await.map_err(wrong_form)? {
        match part.name() {
            Some(wire::SAID_PART) => said = body(&read(part, MAX_CALL).await?.into())?,
            Some(wire::FILE_PART) => {
                let name = part.file_name().unwrap_or("flight").replace("%22", "\"");
                let name = name.replace("%0D", "\r").replace("%0A", "\n");
                file = Some((name, receive(part, max, folder).await?));
            }
            _ => {}
        }
    }
    let missing = || LibraryError::Other(format!("the form has no \"{}\"", wire::FILE_PART));
    let (name, log) = file.ok_or_else(missing)?;
    Ok((said, name, log))
}

fn few(ids: &[String]) -> Result<(), LibraryError> {
    match ids.len() > wire::MAX_IDS {
        true => Err(LibraryError::Other(format!(
            "up to {} flights can be changed at once",
            wire::MAX_IDS
        ))),
        false => Ok(()),
    }
}

async fn edit(Member(library): Member, sent: Bytes) -> Result<StatusCode, Failure> {
    let wire::Change { ids, edit } = body(&sent)?;
    few(&ids)?;
    change(library, async move |library| {
        library.edit(&ids, &edit).await
    })
    .await
}

async fn delete(Member(library): Member, sent: Bytes) -> Result<StatusCode, Failure> {
    let wire::Ids { ids } = body(&sent)?;
    few(&ids)?;
    change(library, async move |library| library.delete(&ids).await).await
}

async fn restore(Member(library): Member, sent: Bytes) -> Result<StatusCode, Failure> {
    let wire::Ids { ids } = body(&sent)?;
    few(&ids)?;
    change(library, async move |library| library.restore(&ids).await).await
}

async fn purge(Member(library): Member, sent: Bytes) -> Result<StatusCode, Failure> {
    let wire::Ids { ids } = body(&sent)?;
    few(&ids)?;
    change(library, async move |library| library.purge(&ids).await).await
}

async fn equipment(Member(library): Member) -> Answer {
    ask(library, async |library| {
        let equipment = library.equipment().await?;
        Ok(wire::AllEquipment { equipment })
    })
    .await
}

async fn name_equipment(
    Member(library): Member,
    Path((_, kind, serial)): Path<(String, String, String)>,
    sent: Bytes,
) -> Result<StatusCode, Failure> {
    let kind = wire::of_word(&kind).ok_or(LibraryError::Unsupported)?;
    let wire::EquipmentName { name } = body(&sent)?;
    change(library, async move |library| {
        let name = name.as_deref();
        library.name_equipment(kind, &serial, name).await
    })
    .await
}
