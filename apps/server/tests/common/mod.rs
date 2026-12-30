//! A server of the tests, on a port of its own.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use dronerefly_flight_log::TimeZones;
use dronerefly_library::{Readers, Zones};
use dronerefly_library_local::Opening;
use dronerefly_library_remote::{Remote, RemoteLibrary};
use dronerefly_server::accounts::{Account, Guest, NewAccount, Role};
use dronerefly_server::{secret, Server, Settings, BASE};
use pollster::block_on;
use tokio::runtime::Runtime;

/// The password of those who have one
pub const PASSWORD: &str = "a few good words";

/// Stopped at the end of the test
pub struct Running {
    runtime: Option<Runtime>,
    pub server: Arc<Server>,
    /// Without a `/` at its end
    pub address: String,
    folder: tempfile::TempDir,
    pub people: HashMap<String, Person>,
}

pub struct Person {
    pub account: Account,
    pub token: String,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_secs(5));
        }
    }
}

/// A server that nobody set up
pub fn new(settings: Settings) -> Running {
    let folder = tempfile::tempdir().unwrap();
    let opening = Opening {
        computer: "test".into(),
        take: false,
        readers: Readers {
            time_zones: Zones::Here(TimeZones::bundled()),
            ..Readers::default()
        },
    };
    let server = Server::open(folder.path(), opening, settings).unwrap();
    let runtime = Runtime::new().unwrap();
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let listener = listener.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let router = server.router();
    runtime.spawn(async { axum::serve(listener, router).await });
    Running {
        runtime: Some(runtime),
        server,
        address,
        folder,
        people: HashMap::new(),
    }
}

/// A server with the libraries `one` and `two`, an administrator called `root` who is a member of
/// neither, and these people with their role in each
pub fn start(people: &[(&str, [Option<Role>; 2])], settings: Settings) -> Running {
    let mut running = new(settings);
    let server = running.server.clone();
    let accounts = &server.accounts;
    let ids = ["one", "two"].map(|name| server.create_library(name).unwrap());
    let password = secret::hash_password(PASSWORD).unwrap();
    let new = |name| NewAccount {
        name,
        password: &password,
    };
    let root = accounts.set_up(&new("root"), &[]).unwrap();
    let mut sign_in = |account: Account| {
        let token = accounts.sign_in(&account.id, "test").unwrap();
        let person = Person { account, token };
        running.people.insert(person.account.name.clone(), person);
    };
    sign_in(root.clone());
    for (name, roles) in people {
        let link = accounts.invite(&root.id, &ids[0], Role::Reader, name);
        let link = link.unwrap();
        let account = accounts.accept(&link, Guest::New(&new(name))).unwrap();
        for (id, role) in ids.iter().zip(roles) {
            accounts.set_role(id, &account.id, *role).unwrap();
        }
        sign_in(account);
    }
    running
}

#[allow(dead_code, reason = "each file of tests uses some")]
impl Running {
    pub fn folder(&self) -> &std::path::Path {
        self.folder.path()
    }

    pub fn block_on<T>(&self, future: impl std::future::Future<Output = T>) -> T {
        self.runtime.as_ref().unwrap().block_on(future)
    }

    /// As when its network is gone
    pub fn stop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_secs(5));
        }
    }

    pub fn token(&self, name: &str) -> &str {
        &self.people[name].token
    }

    pub fn id(&self, name: &str) -> &str {
        &self.people[name].account.id
    }

    pub fn remote(&self, token: Option<&str>) -> Remote {
        let address = format!("{}{BASE}", self.address);
        Remote::new(&address, token.map(str::to_owned)).unwrap()
    }

    /// The only library of someone
    pub fn library(&self, name: &str) -> RemoteLibrary {
        let offered = block_on(self.remote(Some(self.token(name))).libraries()).unwrap();
        assert_eq!(offered.libraries.len(), 1);
        offered.libraries[0].library.clone()
    }
}
