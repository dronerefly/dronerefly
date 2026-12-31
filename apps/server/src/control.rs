//! What the command line asks to the server that runs on the same folder: a backup. Asked on a port
//! that this computer alone reaches, with a secret that is in the folder of the server.

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde::{Deserialize, Serialize};

use crate::accounts::{private, Refusal};
use crate::answer::json;
use crate::backup::Report;
use crate::{secret, Server};

/// In the folder of the server, while it runs
const RUNNING: &str = "running.json";

#[derive(Serialize, Deserialize)]
struct Running {
    address: String,
    secret: String,
}

#[derive(Serialize, Deserialize)]
struct Asked {
    to: PathBuf,
    library: Option<String>,
}

/// The commands are answered until it is dropped
pub struct Control {
    file: PathBuf,
}

impl Drop for Control {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
    }
}

/// Answers the commands of this computer about the server of a folder
pub async fn answer(server: &Arc<Server>, data: &Path) -> std::io::Result<Control> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let running = Running {
        address: format!("http://{}", listener.local_addr()?),
        secret: secret::token(),
    };
    let file = data.join(RUNNING);
    let _ = fs::remove_file(&file);
    let mut written = File::create(&file)?;
    private(&file).map_err(std::io::Error::other)?;
    written.write_all(&serde_json::to_vec(&running)?)?;

    let secret = secret::hash(&running.secret);
    let router = Router::new().route("/backup", post(back_up));
    let router = router.with_state((server.clone(), Arc::<str>::from(secret)));
    tokio::spawn(async { axum::serve(listener, router).await });
    Ok(Control { file })
}

async fn back_up(
    State((server, secret)): State<(Arc<Server>, Arc<str>)>,
    headers: HeaderMap,
    sent: Bytes,
) -> Response {
    let given = headers.get(header::AUTHORIZATION);
    let given = given.and_then(|given| given.to_str().ok()?.strip_prefix("Bearer "));
    if given.is_none_or(|given| secret::hash(given) != *secret) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(asked) = serde_json::from_slice::<Asked>(&sent) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let done = move || server.back_up(&asked.to, asked.library.as_deref());
    let done = tokio::task::spawn_blocking(done).await;
    let done = done.unwrap_or_else(|_| Refusal::told("the backup failed, see the server log"));
    match done {
        Ok(report) => {
            for problem in &report.problems {
                eprintln!("backup: {problem}");
            }
            json(StatusCode::OK, &report)
        }
        Err(error) => {
            eprintln!("backup: {error}");
            json(StatusCode::CONFLICT, &error.to_string())
        }
    }
}

/// Asks the server that runs on a folder to back up in another
pub fn ask_backup(data: &Path, to: &Path, library: Option<&str>) -> Result<Report, String> {
    let away = || {
        let data = data.display();
        format!(
            "no server is running on {data}: start the server, or copy this folder while the \
                 server is stopped"
        )
    };
    let running = match fs::read(data.join(RUNNING)) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(away()),
        read => read.map_err(|error| format!("{}: {error}", data.join(RUNNING).display()))?,
    };
    let running: Running = serde_json::from_slice(&running).map_err(|_| away())?;
    let asked = Asked {
        // The server may have been started elsewhere
        to: std::path::absolute(to).map_err(|error| error.to_string())?,
        library: library.map(str::to_owned),
    };
    let asked = serde_json::to_vec(&asked).map_err(|error| error.to_string())?;
    // No proxy between a computer and itself, and as long as it takes
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        .build()
        .new_agent();
    let answer = agent
        .post(format!("{}/backup", running.address))
        .header("Authorization", format!("Bearer {}", running.secret))
        .send(&asked[..]);
    let mut answer = match answer {
        Ok(answer) => answer,
        // Left there by one that didn't stop well
        Err(ureq::Error::ConnectionFailed) => return Err(away()),
        Err(ureq::Error::Io(error)) if error.kind() == ErrorKind::ConnectionRefused => {
            return Err(away());
        }
        Err(error) => {
            return Err(format!(
                "the server stopped before the backup finished: {error}"
            ))
        }
    };
    let status = answer.status().as_u16();
    let body = answer.body_mut().read_to_vec();
    let body = body.map_err(|error| error.to_string())?;
    let unknown =
        |_| "unexpected response from the server: check that both are the same version".to_owned();
    match status {
        200 => serde_json::from_slice(&body).map_err(unknown),
        409 => Err(serde_json::from_slice(&body).map_err(unknown)?),
        // Something else took its port
        _ => Err(away()),
    }
}
