//! The settings: each is given when the server starts, or else chosen by an administrator and kept in
//! `server.db`. A change counts at once.

use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use dronerefly_flight_log::{
    BoxFuture, DjiApi, KeychainError, KeychainProvider, Keychains, KeychainsRequest, NoKeychains,
};
use url::Url;

use crate::accounts::{self, Accounts, Refusal};

const NAME: &str = "DroneRefly";
const DJI_API: &str = "https://dev.dji.com/openapi/v1/flight-records/keychains";
pub const MEGABYTE: usize = 1_000_000;
const MAX_FILE: usize = 250 * MEGABYTE;
/// A log is held whole in memory, and more to be read
const MOST_MEGABYTES: usize = 4000;

/// What is given when the server starts. None: chosen in its pages.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Shown to those who sign in
    pub name: Option<String>,
    /// The most bytes of a log
    pub max_file: Option<usize>,
    /// The web apps that may sign in, besides that of the server and ours: "https://app.example.com"
    pub web_apps: Option<Vec<String>>,
    /// Key of the DJI API, for encrypted logs that come without keychains
    pub dji_key: Option<String>,
    /// The folder of the web app, as it was built. None: the server has its pages alone.
    pub app: Option<PathBuf>,
    /// Where DJI gives keychains
    pub dji_api: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: None,
            max_file: None,
            web_apps: None,
            dji_key: None,
            app: None,
            dji_api: DJI_API.into(),
        }
    }
}

/// One that an administrator can choose
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Setting {
    Name,
    MaxFile,
    WebApps,
    DjiKey,
    /// That no DJI key is needed: it is asked for no more, until a flight waits for one
    NoDji,
}

impl Setting {
    pub const ALL: [Setting; 5] = [
        Setting::Name,
        Setting::MaxFile,
        Setting::WebApps,
        Setting::DjiKey,
        Setting::NoDji,
    ];

    /// In `server.db` and in the forms
    pub fn key(self) -> &'static str {
        match self {
            Setting::Name => "name",
            Setting::MaxFile => "max-file",
            Setting::WebApps => "web-apps",
            Setting::DjiKey => "dji-key",
            Setting::NoDji => "no-dji",
        }
    }

    pub fn of(key: &str) -> Option<Setting> {
        Setting::ALL.into_iter().find(|one| one.key() == key)
    }

    /// What someone typed, as it is kept. None: as if nothing had been chosen.
    fn read(self, typed: &str) -> Result<Option<String>, Refusal> {
        let typed = typed.trim();
        match self {
            Setting::Name => accounts::name(typed).map(Some),
            Setting::MaxFile => {
                let size = typed.parse().ok();
                match size.filter(|size| (1..=MOST_MEGABYTES).contains(size)) {
                    Some(size) => Ok(Some((size * MEGABYTE).to_string())),
                    None => {
                        Refusal::told(format!("Enter a size between 1 and {MOST_MEGABYTES} MB."))
                    }
                }
            }
            Setting::WebApps => {
                let mut apps = Vec::new();
                for typed in typed.split_whitespace() {
                    let app = web_app(typed)?;
                    if !apps.contains(&app) {
                        apps.push(app);
                    }
                }
                Ok((!apps.is_empty()).then(|| apps.join("\n")))
            }
            Setting::DjiKey => match typed.len() {
                0 => Ok(None),
                1..=256 if typed.chars().all(|c| c.is_ascii_graphic()) => {
                    Ok(Some(typed.to_owned()))
                }
                _ => Refusal::told("This isn't a valid DJI key."),
            },
            Setting::NoDji => Ok((!typed.is_empty()).then(|| "yes".to_owned())),
        }
    }
}

/// The address of a web app: a site alone, by HTTPS
fn web_app(typed: &str) -> Result<String, Refusal> {
    let url = Url::parse(typed).ok().filter(|url| {
        let alone = url.path() == "/" && url.query().is_none() && url.fragment().is_none();
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none() && alone
    });
    match url {
        Some(url) => Ok(url.origin().ascii_serialization()),
        None => Refusal::told(format!(
            "{typed} isn't a valid web app address. Use the format https://app.example.com"
        )),
    }
}

/// The settings that count now
#[derive(Clone)]
pub struct Current {
    pub name: String,
    pub max_file: usize,
    pub web_apps: Vec<String>,
    /// Whether there is one: the key itself is never shown
    pub dji_key: bool,
    /// Whether an administrator said that none is needed
    pub no_dji: bool,
    key: Option<String>,
    keychains: Arc<dyn KeychainProvider>,
}

impl Current {
    /// To ask DJI with, and nothing else
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }
}

pub struct Chosen {
    given: Settings,
    current: RwLock<Arc<Current>>,
}

impl Chosen {
    pub fn open(given: Settings, accounts: &Accounts) -> Result<Arc<Chosen>, Refusal> {
        let current = RwLock::new(Arc::new(current(&given, accounts)?));
        Ok(Arc::new(Chosen { given, current }))
    }

    pub fn now(&self) -> Arc<Current> {
        let current = self.current.read();
        current.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Whether it was given when the server started: it isn't changed here then
    pub fn is_given(&self, setting: Setting) -> bool {
        match setting {
            Setting::Name => self.given.name.is_some(),
            Setting::MaxFile => self.given.max_file.is_some(),
            Setting::WebApps => self.given.web_apps.is_some(),
            Setting::DjiKey => self.given.dji_key.is_some(),
            Setting::NoDji => false,
        }
    }

    pub fn change(
        &self,
        accounts: &Accounts,
        setting: Setting,
        typed: &str,
    ) -> Result<(), Refusal> {
        if self.is_given(setting) {
            return Refusal::told(
                "This setting is set by the server configuration and can't be \
                                  changed here.",
            );
        }
        let value = setting.read(typed)?;
        // Held: of two changes at once, none hides the other
        let mut now = self.current.write().unwrap_or_else(PoisonError::into_inner);
        accounts.set_setting(setting.key(), value.as_deref())?;
        *now = Arc::new(current(&self.given, accounts)?);
        Ok(())
    }
}

fn current(given: &Settings, accounts: &Accounts) -> Result<Current, Refusal> {
    let kept = |setting: Setting| accounts.setting(setting.key());
    let name = match &given.name {
        Some(name) => Some(name.clone()),
        None => kept(Setting::Name)?,
    };
    let max_file = match given.max_file {
        Some(max) => Some(max),
        None => kept(Setting::MaxFile)?.and_then(|max| max.parse().ok()),
    };
    let web_apps = match &given.web_apps {
        Some(apps) => apps.clone(),
        None => {
            let apps = kept(Setting::WebApps)?.unwrap_or_default();
            apps.lines().map(str::to_owned).collect()
        }
    };
    let key = match &given.dji_key {
        Some(key) => Some(key.clone()),
        None => kept(Setting::DjiKey)?,
    };
    Ok(Current {
        name: name.unwrap_or(NAME.into()),
        max_file: max_file.unwrap_or(MAX_FILE),
        web_apps,
        dji_key: key.is_some(),
        no_dji: kept(Setting::NoDji)?.is_some(),
        keychains: match &key {
            Some(key) => Arc::new(DjiApi::new(key).with_endpoint(&given.dji_api)),
            None => Arc::new(NoKeychains),
        },
        key,
    })
}

/// The libraries ask for keychains with the key of the moment
impl KeychainProvider for Chosen {
    fn fetch<'a>(
        &'a self,
        requests: &'a [KeychainsRequest],
    ) -> BoxFuture<'a, Result<Keychains, KeychainError>> {
        let keychains = self.now().keychains.clone();
        Box::pin(async move { keychains.fetch(requests).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_checked() {
        let read = |setting: Setting, typed: &str| setting.read(typed).ok().flatten();
        assert_eq!(read(Setting::MaxFile, " 40 ").as_deref(), Some("40000000"));
        for wrong in ["", "0", "-1", "1.5", "4001", "99999999999999999999"] {
            assert!(Setting::MaxFile.read(wrong).is_err(), "{wrong}");
        }
        let apps = "https://App.example.com/\r\nhttps://app.example.com https://b.org:8443";
        assert_eq!(
            read(Setting::WebApps, apps).as_deref(),
            Some("https://app.example.com\nhttps://b.org:8443")
        );
        assert_eq!(Setting::WebApps.read(" \n").unwrap(), None);
        for wrong in [
            "app.example.com",
            "http://app.example.com",
            "https://app.example.com/page",
            "https://a@app.example.com",
            "https://*.example.com/#",
            "javascript:alert(1)",
        ] {
            assert!(Setting::WebApps.read(wrong).is_err(), "{wrong}");
        }
        assert_eq!(read(Setting::DjiKey, " abc123 ").as_deref(), Some("abc123"));
        assert_eq!(Setting::DjiKey.read(" ").unwrap(), None);
        assert!(Setting::DjiKey.read("two words").is_err());
        assert!(Setting::Name.read(" ").is_err());
    }
}
