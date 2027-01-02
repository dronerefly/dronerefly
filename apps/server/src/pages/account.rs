//! One's own account: devices and password.

use axum::http::StatusCode;
use axum::response::IntoResponse;
use maud::html;

use super::entry::{new_password, told, with_cookie};
use super::libraries::lets_you;
use super::shell::{ago, day, dialog, ends, frame, hidden, icon, problem, At, Head, Icon};
use super::{go, wait, Shown, Stop, Visit};
use crate::accounts::{check_password, Refusal};
use crate::caller::set_cookie;
use crate::secret;

fn page(visit: &Visit, why: Option<&str>) -> Shown {
    let me = visit.me()?;
    let roles = visit.server.accounts.libraries_of(&me.account.id)?;
    let mut libraries = visit.server.library_infos();
    libraries.retain(|library| roles.iter().any(|(id, _)| *id == library.id));
    let sessions = visit.server.accounts.sessions(&me.account.id)?;
    let head = Head {
        at: At::Account,
        title: &me.account.name,
        under: None,
        about: html! { p { "Manage your libraries, devices and password." } },
        actions: html! {
            form method="post" action="/sign-out" { button.button { "Sign out" } }
        },
    };
    let body = html! {
        h2 { "Libraries" }
        @if libraries.is_empty() {
            p.panel.block.weak { "No libraries shared with you yet." }
        } @else {
            div.panel {
                @for library in &libraries {
                    @for (_, role) in roles.iter().filter(|(id, _)| *id == library.id) {
                        div.row.ends-with {
                            span.who {
                                span.face { (icon(Icon::Library)) }
                                span { b { (library.name) } span.weak { (lets_you(*role)) } }
                            }
                            span { (role.title()) }
                        }
                    }
                }
            }
        }
        h2 { "Signed-in devices" }
        div.panel {
            @for session in &sessions {
                div.row.ends-with {
                    span.who {
                        span.face { (icon(Icon::Device)) }
                        span {
                            b {
                                (session.device)
                                @if session.key == me.key { span.tag { "This device" } }
                            }
                            span.weak {
                                "Signed in " (day(session.created_at))
                                @if session.key != me.key {
                                    ", last active: " (ago(session.used_at).to_lowercase())
                                }
                            }
                        }
                    }
                    @if session.key != me.key {
                        form method="post" action="/manage/account/device" {
                            (hidden(&[("key", &session.key)]))
                            button.button { "Sign out" }
                        }
                    }
                }
            }
        }
        h2 { "Security" }
        // Without scripts, the window stays closed
        noscript { (problem(why)) }
        div.panel {
            div.row.ends-with {
                span { b { "Password" } }
                button.button type="button" popovertarget="password"
                    aria-label="Change: Password" { "Change" }
            }
        }
        (dialog("password", "Change password", html! {
            p.weak { "You'll be signed out on your other devices." }
            form method="post" action="/manage/account/password" data-opens[why.is_some()] {
                (problem(why))
                input type="hidden" name="name" autocomplete="username" value=(me.account.name);
                label.field {
                    "Current password"
                    input name="current" type="password" autocomplete="current-password" required;
                }
                (new_password("New password"))
                (ends("password", html! { button.button.main { "Change password" } }))
            }
        }))
    };
    let page = frame(visit, &me, head, body);
    Ok(match why {
        Some(_) => (StatusCode::BAD_REQUEST, page).into_response(),
        None => page,
    })
}

pub fn show(visit: &Visit) -> Shown {
    page(visit, None)
}

pub fn password(visit: &Visit) -> Shown {
    let me = visit.me()?;
    let password = visit.field("password");
    if let Err(why) = told(check_password(password))? {
        return page(visit, Some(&why));
    }
    match visit.check(&me.account.name, visit.field("current")) {
        Ok(Some(_)) => {}
        Ok(None) => return page(visit, Some("Incorrect current password.")),
        Err(Stop::Busy(seconds)) => return page(visit, Some(&wait(seconds))),
        Err(stop) => return Err(stop),
    }
    let hash = secret::hash_password(password);
    let hash = hash.ok_or_else(|| Refusal::Failed("a password can't be hashed".into()))?;
    let accounts = &visit.server.accounts;
    let done = accounts.set_password(&me.account.id, &hash, Some(&me.key));
    let done = done.map(|()| "Password changed.".to_owned());
    visit.told(&me, "/manage/account", done)
}

/// Signs out one of one's own devices
pub fn device(visit: &Visit) -> Shown {
    let me = visit.me()?;
    let accounts = &visit.server.accounts;
    let done = accounts.sign_out(&me.account.id, visit.field("key"));
    let done = done.map(|()| "Device signed out.".to_owned());
    visit.told(&me, "/manage/account", done)
}

pub fn sign_out(visit: &Visit) -> Shown {
    if let Some((me, key)) = visit.known()? {
        visit.server.accounts.sign_out(&me.id, &key)?;
    }
    Ok(with_cookie(
        go("/sign-in"),
        &set_cookie(None, visit.origin()),
    ))
}
