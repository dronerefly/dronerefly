//! What the server holds, and its settings, for its administrators.

use maud::{html, Html};

use super::shell::{day, dialog, ends, frame, hidden, number, At, Head};
use super::{Shown, Stop, Visit};
use crate::backup::Last;
use crate::settings::{Setting, MEGABYTE};

fn fact(name: &str, value: &str, about: &str) -> Html {
    html! {
        div.row.fact {
            dt { b { (name) } @if !about.is_empty() { span.weak { (about) } } }
            dd { (value) }
        }
    }
}

/// When the last backup was made, and where or how
fn last_backup(last: &Last) -> (String, String) {
    let date = |at: &String| at.parse().map(day).unwrap_or_default();
    let failed = last.failed.as_ref().map(|at| {
        let day = date(at);
        format!("The one of {day} missed something: the log of the server tells what.")
    });
    match &last.made {
        Some((at, folder)) => (date(at), failed.unwrap_or(format!("In {folder}"))),
        None => {
            let how = "Made by the command dronerefly-server backup.";
            ("Never".to_owned(), failed.unwrap_or(how.into()))
        }
    }
}

/// "3.2 GB"
fn bytes(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 999.5 && unit + 1 < units.len() {
        value /= 1000.0;
        unit += 1;
    }
    match unit > 0 && value < 9.95 {
        true => format!("{value:.1} {}", units[unit]),
        false => format!("{value:.0} {}", units[unit]),
    }
}

fn one_setting(name: &str, setting: Setting, value: &str, about: &str, given: bool) -> Html {
    html! {
        div.row.ends-with {
            span {
                b { (name) }
                span.value { (value) }
                span.weak { (about) @if given { " Set when the server started." } }
            }
            @if !given {
                button.button type="button" popovertarget=(setting.key())
                    aria-label={ "Change: " (name) } { "Change" }
            }
        }
    }
}

/// The window that changes a setting, and what else it offers
fn change_dialog(setting: Setting, title: &str, fields: Html, more: Html) -> Html {
    let id = setting.key();
    let body = html! {
        form method="post" {
            (hidden(&[("setting", id)]))
            (fields)
            (ends(id, html! { button.button.main { "Save" } }))
        }
        (more)
    };
    dialog(id, title, body)
}

pub fn change(visit: &Visit) -> Shown {
    let me = visit.admin()?;
    let setting = Setting::of(visit.field("setting")).ok_or(Stop::NotThere)?;
    let value = visit.field("value");
    let server = &visit.server;
    let changed = server.settings.change(&server.accounts, setting, value);
    if changed.is_ok() && setting == Setting::DjiKey {
        server.read_again();
    }
    let done = changed.map(|()| match setting {
        Setting::Name => format!("The server is now called {}.", server.now().name),
        Setting::DjiKey if server.now().dji_key => "The DJI key was saved.".to_owned(),
        Setting::DjiKey => "The DJI key was removed.".to_owned(),
        Setting::MaxFile => {
            let max = bytes(server.now().max_file as u64);
            format!("Logs up to {max} can now be imported.")
        }
        Setting::WebApps => "The web apps were saved.".to_owned(),
    });
    visit.told(&me, "/manage/server", done)
}

pub fn show(visit: &Visit) -> Shown {
    let me = visit.admin()?;
    let now = visit.server.now();
    let libraries = visit.server.library_infos();
    let flights = libraries.iter().filter_map(|library| library.count).sum();
    let accounts = visit.server.accounts.all()?.len() as u64;
    let (backup, about_backup) = last_backup(&Last::of(&visit.server.accounts)?);
    let head = Head {
        at: At::Server,
        title: "Server",
        under: None,
        about: html! { p { "What it holds, and its settings." } },
        actions: html! {},
    };
    let set = |name, setting, value: &str, about: &str| {
        let given = visit.server.settings.is_given(setting);
        one_setting(name, setting, value, about, given)
    };
    let web_apps = match now.web_apps.is_empty() {
        true => "None".to_owned(),
        false => now.web_apps.join(", "),
    };
    let megabytes = now.max_file / MEGABYTE;
    let body = html! {
        h2 { "Contents" }
        dl.panel {
            (fact("Libraries", &number(libraries.len() as u64), ""))
            (fact("Flights", &number(flights), "Without those in the trash"))
            (fact("Space used", &bytes(visit.server.size()), "By all the libraries"))
            (fact("Accounts", &number(accounts), ""))
            (fact("Last backup", &backup, &about_backup))
            (fact("Version", env!("CARGO_PKG_VERSION"), ""))
        }
        h2 { "Settings" }
        div.panel {
            (set("Name", Setting::Name, &now.name, "Shown on these pages and in the app."))
            (set(
                "DJI key",
                Setting::DjiKey,
                if now.dji_key { "Set" } else { "Not set" },
                "Reads encrypted DJI logs that come without their keychains.",
            ))
            (set(
                "Largest log",
                Setting::MaxFile,
                &bytes(now.max_file as u64),
                "Reading one may take ten times its size in memory.",
            ))
        }
        h2 { "Advanced" }
        div.panel {
            (set(
                "Other web apps",
                Setting::WebApps,
                &web_apps,
                "Those that may ask to sign in, besides this server's and app.dronerefly.com.",
            ))
        }
        (change_dialog(Setting::Name, "Name of the server", html! {
            label.field {
                "Name"
                input name="value" required maxlength="64" value=(now.name) autocomplete="off";
            }
        }, html! {}))
        (change_dialog(Setting::DjiKey, "DJI key", html! {
            p.weak {
                "The App key of your app on the DJI developer website. It is kept as it is in the \
                 database of the server, and never shown again. Logs that wait for a key are then read."
            }
            label.field {
                @if now.dji_key { "New key" } @else { "Key" }
                input name="value" type="password" required maxlength="256" autocomplete="off";
            }
        }, html! {
            @if now.dji_key {
                form.apart method="post" {
                    (hidden(&[("setting", Setting::DjiKey.key()), ("value", "")]))
                    button.button.danger { "Remove the key" }
                }
            }
        }))
        (change_dialog(Setting::MaxFile, "Largest log", html! {
            label.field {
                "Size in MB"
                input name="value" type="number" inputmode="numeric" min="1" max="4000" required
                    value=(megabytes) autocomplete="off";
                small { "A larger one is refused when it is imported" }
            }
        }, html! {}))
        (change_dialog(Setting::WebApps, "Other web apps", html! {
            p.weak {
                "Add only those you trust: someone who says yes to one gives it their libraries."
            }
            label.field {
                "Addresses"
                textarea name="value" rows="4" spellcheck="false" autocapitalize="none"
                    placeholder="https://app.example.com" { (now.web_apps.join("\n")) }
                small { "One on each line" }
            }
        }, html! {}))
    };
    Ok(frame(visit, &me, head, body))
}

#[cfg(test)]
mod tests {
    use super::bytes;

    #[test]
    fn sizes_are_short() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(3_240_000_000), "3.2 GB");
        assert_eq!(bytes(268_435_456), "268 MB");
        assert_eq!(bytes(999_900), "1.0 MB");
    }
}
