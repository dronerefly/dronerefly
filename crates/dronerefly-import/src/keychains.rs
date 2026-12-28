//! Keychains of the encrypted DJI logs: fetched from the DJI API with a key, which only the
//! providers hold. Importers never see the key, and do no network: a
//! provider is called before them, by whoever opens the log.

#[cfg(feature = "dji-api")]
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
#[cfg(feature = "dji-api")]
use std::sync::{Mutex, PoisonError};

use crate::dji::{Keychains, KeychainsRequest};

/// A future the providers return: `Send` on native targets, where it may run
/// on another thread; not on the web, where futures run on the page's only thread
#[cfg(not(target_arch = "wasm32"))]
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
#[cfg(target_arch = "wasm32")]
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// `Send + Sync` on native targets, nothing on the web
#[cfg(not(target_arch = "wasm32"))]
pub trait Shared: Send + Sync {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send + Sync> Shared for T {}
#[cfg(target_arch = "wasm32")]
pub trait Shared {}
#[cfg(target_arch = "wasm32")]
impl<T> Shared for T {}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeychainError {
    #[error("no DJI key is set")]
    NoKey,
    #[error("the DJI API gave no keychains: {0}")]
    Api(String),
}

pub trait KeychainProvider: Shared {
    /// The keychains for the first of the requests the DJI API accepts: the next one is tried
    /// when it rejects the department of the previous one
    fn fetch<'a>(
        &'a self,
        requests: &'a [KeychainsRequest],
    ) -> BoxFuture<'a, Result<Keychains, KeychainError>>;
}

/// No key: encrypted logs wait
pub struct NoKeychains;

impl KeychainProvider for NoKeychains {
    fn fetch<'a>(
        &'a self,
        _requests: &'a [KeychainsRequest],
    ) -> BoxFuture<'a, Result<Keychains, KeychainError>> {
        Box::pin(async { Err(KeychainError::NoKey) })
    }
}

/// The DJI API, with the user's own key
#[cfg(feature = "dji-api")]
pub struct DjiApi {
    api_key: String,
    /// Another URL for the keychains: a proxy, for browsers the DJI API refuses (CORS)
    endpoint: Option<String>,
    /// The department accepted for the logs of each one that was rejected: tried first for the next
    /// ones, which then take one request rather than up to four
    accepted: Mutex<BTreeMap<u8, u8>>,
}

#[cfg(feature = "dji-api")]
impl DjiApi {
    pub fn new(api_key: impl Into<String>) -> Self {
        DjiApi {
            api_key: api_key.into(),
            endpoint: None,
            accepted: Mutex::default(),
        }
    }

    /// Asks this URL instead of the DJI API: a proxy that forwards to it
    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = Some(endpoint.into());
        self
    }
}

#[cfg(feature = "dji-api")]
impl DjiApi {
    /// The requests of a log, in the order to try them: its own department first, but when another
    /// one was accepted in its place
    fn in_order<'a>(&self, requests: &'a [KeychainsRequest]) -> Vec<&'a KeychainsRequest> {
        let mut all: Vec<_> = requests.iter().collect();
        let accepted = self.accepted.lock().unwrap_or_else(PoisonError::into_inner);
        let own = requests.first().map(|request| request.department);
        if let Some(first) = own.and_then(|own| accepted.get(&own)) {
            all.sort_by_key(|request| request.department != *first);
        }
        all
    }

    fn accepts(&self, requests: &[KeychainsRequest], department: u8) {
        let Some(own) = requests.first().map(|request| request.department) else {
            return;
        };
        let mut accepted = self.accepted.lock().unwrap_or_else(PoisonError::into_inner);
        accepted.insert(own, department);
    }
}

#[cfg(feature = "dji-api")]
impl std::fmt::Debug for DjiApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the key
        f.write_str("DjiApi")
    }
}

#[cfg(feature = "dji-api")]
impl KeychainProvider for DjiApi {
    fn fetch<'a>(
        &'a self,
        requests: &'a [KeychainsRequest],
    ) -> BoxFuture<'a, Result<Keychains, KeychainError>> {
        Box::pin(async move {
            let mut result = Err(KeychainError::Api("no keychains request".into()));
            for request in self.in_order(requests) {
                // Blocking on native targets: the backends run imports off the UI thread
                #[cfg(not(target_arch = "wasm32"))]
                let response = request.fetch(&self.api_key, self.endpoint.as_deref());
                #[cfg(target_arch = "wasm32")]
                let response = request
                    .fetch_async(&self.api_key, self.endpoint.as_deref())
                    .await;
                match response {
                    Ok(keychains) => {
                        self.accepts(requests, request.department);
                        return Ok(keychains);
                    }
                    Err(error) => {
                        let rejected = error.is_department_rejected();
                        result = Err(KeychainError::Api(error.to_string()));
                        if !rejected {
                            break;
                        }
                    }
                }
            }
            result
        })
    }
}

#[cfg(all(test, feature = "dji-api"))]
mod tests {
    use super::*;

    #[test]
    fn the_department_accepted_for_a_log_is_tried_first_for_the_next() {
        let requests = |departments: [u8; 3]| {
            departments.map(|department| KeychainsRequest {
                department,
                ..KeychainsRequest::default()
            })
        };
        let api = DjiApi::new("");
        let order = |requests: &[KeychainsRequest]| -> Vec<u8> {
            let ordered = api.in_order(requests);
            ordered.iter().map(|request| request.department).collect()
        };
        let sdk = requests([1, 3, 2]);
        assert_eq!(order(&sdk), [1, 3, 2]);
        api.accepts(&sdk, 2);
        assert_eq!(order(&sdk), [2, 1, 3]);
        // Those of another app keep their own
        assert_eq!(order(&requests([3, 2, 7])), [3, 2, 7]);
    }
}
