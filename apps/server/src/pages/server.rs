//! What the server holds, and its settings, for its administrators.

use maud::{html, Html};

use super::shell::{day, dialog, ends, frame, hidden, icon, number, At, Head, Icon};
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
        format!("The backup of {day} was incomplete. See the server log for details.")
    });
    match &last.made {
        Some((at, folder)) => (date(at), failed.unwrap_or(format!("In {folder}"))),
        None => {
            let how = "Run the dronerefly-server backup command to create one.";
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

fn one_setting(name: &str, setting: Setting, value: Html, about: &str, given: bool) -> Html {
    html! {
        div.row.ends-with {
            span {
                b { (name) }
                span.value { (value) }
                span.weak { (about) @if given { " Set by the server configuration." } }
            }
            @if !given {
                button.button type="button" popovertarget=(setting.key())
                    aria-label={ "Change: " (name) } { "Change" }
            }
        }
    }
}

/// What a server without a DJI key shows first, with how many flights wait for it
fn asks_key(waiting: u64) -> Html {
    html! {
        section.asks {
            (icon(Icon::Warning))
            div {
                h2 { "Encrypted DJI logs can't be opened" }
                p {
                    "Recent DJI logs are encrypted. To open them, add a free App Key from the "
                    (developer()) "."
                }
                @if waiting > 0 {
                    p.waits {
                        (number(waiting))
                        @if waiting == 1 { " flight is" } @else { " flights are" }
                        " waiting for a key."
                    }
                }
                div.does {
                    button.button.main type="button" popovertarget=(Setting::DjiKey.key()) {
                        "Add DJI key"
                    }
                    @if waiting == 0 {
                        form method="post" {
                            (hidden(&[("setting", Setting::NoDji.key()), ("value", "yes")]))
                            button.button.quiet { "Not needed" }
                        }
                    }
                }
            }
        }
    }
}

/// Where DJI gives a key
fn developer() -> Html {
    html! {
        a.link href="https://developer.dji.com/user" target="_blank" rel="noopener" {
            "DJI developer website"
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
        Setting::Name => format!("Server renamed to {}.", server.now().name),
        Setting::DjiKey if server.now().dji_key => "DJI key saved.".to_owned(),
        Setting::DjiKey => "DJI key removed.".to_owned(),
        Setting::MaxFile => {
            let max = bytes(server.now().max_file as u64);
            format!("Logs up to {max} can now be imported.")
        }
        Setting::WebApps => "Web apps saved.".to_owned(),
        Setting::NoDji => "You can still add a DJI key in the settings.".to_owned(),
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
        about: html! { p { "Usage and settings." } },
        actions: html! {},
    };
    let lacks_key = visit.server.lacks_key();
    let set = |name, setting, value: Html, about: &str| {
        let given = visit.server.settings.is_given(setting);
        one_setting(name, setting, value, about, given)
    };
    let web_apps = match now.web_apps.is_empty() {
        true => "None".to_owned(),
        false => now.web_apps.join(", "),
    };
    let megabytes = now.max_file / MEGABYTE;
    let body = html! {
        @if let Some(waiting) = lacks_key { (asks_key(waiting)) }
        h2 { "Usage" }
        dl.panel {
            (fact("Libraries", &number(libraries.len() as u64), ""))
            (fact("Flights", &number(flights), "Not including trash"))
            (fact("Storage used", &bytes(visit.server.size()), "Across all libraries"))
            (fact("Accounts", &number(accounts), ""))
            (fact("Last backup", &backup, &about_backup))
            (fact("Version", env!("CARGO_PKG_VERSION"), ""))
        }
        h2 { "Settings" }
        div.panel {
            (set("Name", Setting::Name, html! { (now.name) }, "Shown on these pages and in the app."))
            // Asked for above otherwise
            @if lacks_key.is_none() {
                (set(
                    "DJI key",
                    Setting::DjiKey,
                    html! {
                        @if now.dji_key {
                            span.good { (icon(Icon::Check)) "Set" }
                        } @else {
                            "Not set"
                        }
                    },
                    "Used to open encrypted DJI logs.",
                ))
            }
            (set(
                "Maximum log size",
                Setting::MaxFile,
                html! { (bytes(now.max_file as u64)) },
                "Importing a log can use up to 10 times this size in memory.",
            ))
        }
        h2 { "Advanced" }
        div.panel {
            (set(
                "Allowed web apps",
                Setting::WebApps,
                html! { (web_apps) },
                "Other web apps that can sign in to this server. app.dronerefly.com is always \
                 allowed.",
            ))
        }
        (change_dialog(Setting::Name, "Server name", html! {
            label.field {
                "Name"
                input name="value" required maxlength="64" value=(now.name) autocomplete="off";
            }
        }, html! {}))
        (change_dialog(Setting::DjiKey, "DJI key", html! {
            p.weak {
                "The App Key from the " (developer()) ". The key is stored unencrypted in the \
                 server database and won't be shown again. Logs waiting for a key are then \
                 opened."
            }
            label.field {
                @if now.dji_key { "New key" } @else { "Key" }
                input name="value" type="password" required maxlength="256" autocomplete="off";
            }
        }, html! {
            @if now.dji_key {
                form.apart method="post" {
                    (hidden(&[("setting", Setting::DjiKey.key()), ("value", "")]))
                    button.button.danger { "Remove key" }
                }
            }
        }))
        (change_dialog(Setting::MaxFile, "Maximum log size", html! {
            label.field {
                "Size in MB"
                input name="value" type="number" inputmode="numeric" min="1" max="4000" required
                    value=(megabytes) autocomplete="off";
                small { "Larger logs can't be imported" }
            }
        }, html! {}))
        (change_dialog(Setting::WebApps, "Allowed web apps", html! {
            p.weak {
                "Only add apps you trust. They get access to the libraries of anyone who signs in \
                 with them."
            }
            label.field {
                "Addresses"
                textarea name="value" rows="4" spellcheck="false" autocapitalize="none"
                    placeholder="https://app.example.com" { (now.web_apps.join("\n")) }
                small { "One per line" }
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
