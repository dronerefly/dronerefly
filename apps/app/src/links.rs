//! Logs opened by their address on the web: those the address of the page links to, with `?url=`, and
//! those the user gives. The address of the page then links to them, to share it or load it again.

use std::cell::RefCell;
use std::rc::Rc;

use nsh_core::element::SubmitBehavior;
use nsh_core::prelude::*;
use web_sys::Url;

use crate::app::Tabs;
use crate::controls::{button, field};
use crate::held::Held;
use crate::libraries::SESSION;
use crate::look::{self, small};
use crate::opening::{self, LogFile};

/// The parameter of the page's address that links to a log. It may be there several times.
const LINK: &str = "url";

pub struct Link {
    pub url: String,
    /// The end of its address
    pub name: String,
}

impl Link {
    /// The log at a full address; none when it isn't one of the web
    fn typed(typed: &str) -> Option<Link> {
        Link::to(&Url::new(typed.trim()).ok()?)
    }

    /// The log at an address as the page has it: full, or beside the page
    fn written(written: &str, page: &Url) -> Option<Link> {
        Link::to(&Url::new_with_base(written.trim(), &page.href()).ok()?)
    }

    fn to(url: &Url) -> Option<Link> {
        if !matches!(url.protocol().as_str(), "http:" | "https:") {
            return None;
        }
        let path = url.pathname();
        let end = path.rsplit('/').next().unwrap_or_default();
        let name = js_sys::decode_uri_component(end).map_or_else(|_| end.to_owned(), String::from);
        Some(Link {
            name: if name.is_empty() { url.host() } else { name },
            url: url.href(),
        })
    }

    pub async fn download(self) -> Result<Vec<u8>, String> {
        let name = self.name;
        if Link::typed(&self.url).is_none() {
            return Err(format!("Couldn't open {name}: this isn't a web address."));
        }
        match fetch(self.url.as_str()).await {
            Ok(answer) if answer.ok() => Ok(answer.body),
            Ok(answer) => Err(format!(
                "Couldn't download {name}: the site returned an error ({}).",
                answer.status()
            )),
            // The browser doesn't tell a site that is down from one that keeps its files from the
            // pages of other sites
            Err(_) => Err(format!(
                "Couldn't download {name}: the site can't be reached, or doesn't allow downloads \
                 from other sites. Download the file yourself, then open it here."
            )),
        }
    }
}

/// What the address of the page links to, which only NSH is to write: it puts its own back when a
/// menu closes
#[derive(Default)]
pub struct Links {
    /// As they are written there
    written: RefCell<Vec<String>>,
    /// The addresses of the flights that came by one, with their ids
    flights: RefCell<Vec<(String, String)>>,
}

impl Links {
    fn write(&self, page: &Url) {
        let params = page.search_params();
        params.delete(LINK);
        for link in &*self.written.borrow() {
            params.append(LINK, link);
        }
        // Too long an address is refused: the page keeps the one it has
        let _ = set_app_url(page.href());
    }
}

fn page() -> Option<Url> {
    Url::new(&web_sys::window()?.location().href().ok()?).ok()
}

/// What the address of the page links to, as it is written there
fn written(page: &Url) -> Vec<String> {
    let all = page.search_params().get_all(LINK);
    let all = all.iter().filter_map(|link| link.as_string());
    all.filter(|link| !link.trim().is_empty()).collect()
}

/// The logs the page links to, each once. They go to the library of the page, which is shown: a link
/// adds nothing to a server.
pub fn of_the_page(tabs: &Tabs) -> Vec<LogFile> {
    let Some(page) = page().filter(|_| !tabs.libraries.served) else {
        return Vec::new();
    };
    let all = written(&page);
    tabs.opening.links.written.replace(all.clone());
    let mut links: Vec<Link> = Vec::new();
    for written in all {
        match Link::written(&written, &page) {
            Some(link) if links.iter().any(|other| other.url == link.url) => {}
            Some(link) => links.push(link),
            // Told with what came of the others
            None => links.push(Link {
                name: written.clone(),
                url: written,
            }),
        }
    }
    if !links.is_empty() {
        tabs.libraries.current.set(SESSION.into());
    }
    links.into_iter().map(LogFile::Link).collect()
}

/// A flight came from this address, which the page links to from now on. Not when it went to a
/// server, whose flights have their own place.
pub fn keep(tabs: &Tabs, home: &Held, url: &str, id: &str) {
    if !matches!(home, Held::Memory(_)) {
        return;
    }
    link(tabs, url, id);
}

/// The page links to these flights again
pub fn keep_again(tabs: &Tabs, gone: &[(String, String)]) {
    for (url, id) in gone {
        link(tabs, url, id);
    }
}

fn link(tabs: &Tabs, url: &str, id: &str) {
    let links = &tabs.opening.links;
    let flight = (url.to_owned(), id.to_owned());
    links.flights.borrow_mut().push(flight);
    let Some(page) = page() else {
        return;
    };
    let is_it = |link: &String| Link::written(link, &page).is_some_and(|link| link.url == url);
    if !links.written.borrow().iter().any(is_it) {
        links.written.borrow_mut().push(url.to_owned());
        links.write(&page);
    }
}

/// These flights are removed: loading the page again doesn't bring them back. Gives the addresses
/// they came by, with their ids.
pub fn forget(tabs: &Tabs, ids: &[&str]) -> Vec<(String, String)> {
    let links = &tabs.opening.links;
    let (gone, kept) = (links.flights.take().into_iter()).partition(|(_, id)| ids.contains(&&**id));
    let gone: Vec<(String, String)> = gone;
    links.flights.replace(kept);
    let Some(page) = page().filter(|_| !gone.is_empty()) else {
        return gone;
    };
    links.written.borrow_mut().retain(|link| {
        let link = Link::written(link, &page);
        !link.is_some_and(|link| gone.iter().any(|(url, _)| *url == link.url))
    });
    links.write(&page);
    gone
}

/// Asks for the address of a log, then opens it
pub fn ask(tabs: &Rc<Tabs>) {
    let (tabs, dialogs) = (tabs.clone(), tabs.dialogs);
    dialogs.show("Open from URL", 460.0, move || {
        let typed = signal(String::new());
        let wrong = signal(false);
        let of = tabs.clone();
        let open = Rc::new(move || {
            let address = typed.get_untracked();
            if address.trim().is_empty() {
                return;
            }
            let Some(link) = Link::typed(&address) else {
                return wrong.set(true);
            };
            dialogs.close();
            opening::open(&of, vec![LogFile::Link(link)]);
        });
        let entered = open.clone();
        let field = field()
            .value(move || typed.get())
            .on_change(move |text: &str| {
                batch(|| {
                    typed.set(text.to_owned());
                    wrong.set(false);
                });
            })
            .on_submit(move |_: &str| entered())
            .submit_behavior(SubmitBehavior::Submit)
            .auto_focus(true)
            .placeholder("https://example.com/flight.txt")
            .label("File address");
        let says = move || match wrong.get() {
            true => "Enter a full address, starting with https://",
            false => "The file is downloaded straight to your browser.",
        };
        view()
            .px(px(20.0))
            .pb(px(18.0))
            .gap(px(10.0))
            .child(small("File address"))
            .child(field)
            .child(
                small(move || SharedString::from(says()))
                    .style_when(move || wrong.get(), |s| s.text_color(look::ERROR)),
            )
            .child(
                view()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .mt(px(4.0))
                    .child(button("Cancel", false, move || dialogs.close()))
                    .child(
                        button("Open", true, move || open())
                            .disabled(move || typed.with(|typed| typed.trim().is_empty())),
                    ),
            )
    });
}
