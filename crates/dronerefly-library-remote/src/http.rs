//! One request and its answer: by the browser on the web, by `ureq` elsewhere.

use dronerefly_library::LibraryError;

pub struct Request {
    pub method: Method,
    pub url: String,
    pub token: Option<String>,
    /// Its type and its bytes
    pub body: Option<(String, Vec<u8>)>,
    /// The most bytes to read of the answer
    pub limit: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

#[cfg(target_arch = "wasm32")]
impl Method {
    fn name(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        }
    }
}

pub struct Response {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub disposition: Option<String>,
    pub bytes: Vec<u8>,
}

fn unavailable(error: impl std::fmt::Display) -> LibraryError {
    LibraryError::Unavailable(error.to_string())
}

fn seconds(header: &str) -> Option<u64> {
    header.trim().parse().ok()
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub struct Client(ureq::Agent);

#[cfg(not(target_arch = "wasm32"))]
impl Client {
    pub fn new() -> Self {
        use std::time::Duration;

        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .user_agent("dronerefly")
            .timeout_connect(Some(Duration::from_secs(10)))
            // The server may read a long log before it answers
            .timeout_recv_response(Some(Duration::from_secs(300)))
            .timeout_recv_body(Some(Duration::from_secs(600)))
            .build();
        Client(config.new_agent())
    }

    pub async fn send(&self, request: Request) -> Result<Response, LibraryError> {
        use std::io::Read;

        let Request {
            method,
            url,
            token,
            body,
            limit,
        } = request;
        let token = token.map(|token| format!("Bearer {token}"));
        let mut answer = match body {
            Some((kind, bytes)) => {
                let mut asked = match method {
                    Method::Put => self.0.put(url),
                    Method::Patch => self.0.patch(url),
                    Method::Delete => self.0.delete(url).force_send_body(),
                    Method::Get | Method::Post => self.0.post(url),
                };
                if let Some(token) = token {
                    asked = asked.header("Authorization", token);
                }
                // A server that refuses a large file says so before it is sent
                if bytes.len() > 1 << 20 {
                    asked = asked.header("Expect", "100-continue");
                }
                asked.header("Content-Type", kind).send(&bytes[..])
            }
            None => {
                let mut asked = self.0.get(url);
                if let Some(token) = token {
                    asked = asked.header("Authorization", token);
                }
                asked.call()
            }
        }
        .map_err(unavailable)?;

        let header = |name: &str| {
            let value = answer.headers().get(name)?.to_str().ok()?;
            Some(value.to_owned())
        };
        let (retry_after, disposition) = (header("Retry-After"), header("Content-Disposition"));
        let status = answer.status().as_u16();
        let mut bytes = Vec::new();
        // Counted once decompressed
        let mut reader = answer.body_mut().as_reader().take(limit + 1);
        reader.read_to_end(&mut bytes).map_err(unavailable)?;
        too_long(&bytes, limit)?;
        Ok(Response {
            status,
            retry_after: retry_after.as_deref().and_then(seconds),
            disposition,
            bytes,
        })
    }
}

#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
pub struct Client;

#[cfg(target_arch = "wasm32")]
impl Client {
    pub fn new() -> Self {
        Client
    }

    pub async fn send(&self, request: Request) -> Result<Response, LibraryError> {
        let method = ehttp::Method::parse(request.method.name()).map_err(unavailable)?;
        let mut asked = ehttp::Request::new(method, request.url, ehttp::Headers::default());
        asked.timeout = None;
        // The cookie of the page goes to its own server, never to another
        asked.credentials = ehttp::Credentials::SameOrigin;
        if let Some(token) = request.token {
            asked = asked.with_header("Authorization", format!("Bearer {token}"));
        }
        if let Some((kind, bytes)) = request.body {
            asked = asked.with_header("Content-Type", kind).with_body(bytes);
        }
        let answer = ehttp::fetch_async(asked).await.map_err(unavailable)?;
        too_long(&answer.bytes, request.limit)?;
        Ok(Response {
            status: answer.status,
            retry_after: answer.headers.get("Retry-After").and_then(seconds),
            disposition: answer.headers.get("Content-Disposition").map(str::to_owned),
            bytes: answer.bytes,
        })
    }
}

fn too_long(bytes: &[u8], limit: u64) -> Result<(), LibraryError> {
    match bytes.len() as u64 > limit {
        true => Err(LibraryError::TooLarge { limit: Some(limit) }),
        false => Ok(()),
    }
}
