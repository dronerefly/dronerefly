//! One's own account: password, libraries and devices.

use axum::http::StatusCode;
use axum::response::IntoResponse;
use maud::html;

use super::entry::{means, new_password, told, with_cookie};
use super::{day, go, problem, wait, Shown, Stop, Visit};
use crate::accounts::{check_password, Refusal};
use crate::caller::set_cookie;
use crate::secret;

fn page(visit: &Visit, why: Option<&str>) -> Shown {
    let (me, key) = visit.me()?;
    let accounts = &visit.server.accounts;
    let roles = accounts.libraries_of(&me.id)?;
    let libraries = visit
        .server
        .library_names()
        .into_iter()
        .filter_map(|(id, name)| {
            let (_, role) = roles.iter().find(|(library, _)| *library == id)?;
            Some((name, *role))
        });
    let libraries: Vec<_> = libraries.collect();
    let sessions = accounts.sessions(&me.id)?;
    let body = html! {
        h2 { "Libraries" }
        @if libraries.is_empty() {
            p.weak { "None is shared with you yet." }
        } @else {
            ul.rows {
                @for (name, role) in &libraries {
                    li {
                        div.what { (name) span.weak { (role.title()) ": " (means(*role)) } }
                    }
                }
            }
        }
        h2 { "Devices signed in" }
        ul.rows {
            @for session in &sessions {
                li {
                    div.what {
                        (session.device)
                        span.weak {
                            @if session.key == key { "This one, since " (day(session.created_at)) }
                            @else { "Last used on " (day(session.used_at)) }
                        }
                    }
                    @if session.key != key {
                        form method="post" action="/account/device" {
                            input type="hidden" name="key" value=(session.key);
                            button { "Sign out" }
                        }
                    }
                }
            }
        }
        h2 { "Password" }
        (problem(why))
        form method="post" action="/account/password" {
            input type="hidden" name="name" autocomplete="username" value=(me.name);
            label {
                span { "Current password" }
                input name="current" type="password" autocomplete="current-password" required;
            }
            (new_password("New password"))
            button { "Change" }
        }
        p.weak { "Your other devices will have to sign in again." }
    };
    let page = super::show(&me.name, Some(&me), body);
    Ok(match why {
        Some(_) => (StatusCode::BAD_REQUEST, page).into_response(),
        None => page,
    })
}

pub fn show(visit: &Visit) -> Shown {
    page(visit, None)
}

pub fn password(visit: &Visit) -> Shown {
    let (me, key) = visit.me()?;
    let password = visit.field("password");
    if let Err(why) = told(check_password(password))? {
        return page(visit, Some(&why));
    }
    match visit.check(&me.name, visit.field("current")) {
        Ok(Some(_)) => {}
        Ok(None) => return page(visit, Some("This isn't your current password.")),
        Err(Stop::Busy(seconds)) => return page(visit, Some(&wait(seconds))),
        Err(stop) => return Err(stop),
    }
    let hash = secret::hash_password(password);
    let hash = hash.ok_or_else(|| Refusal::Failed("a password can't be hashed".into()))?;
    visit
        .server
        .accounts
        .set_password(&me.id, &hash, Some(&key))?;
    Ok(go("/account"))
}

/// Signs out one of one's own devices
pub fn device(visit: &Visit) -> Shown {
    let (me, _) = visit.me()?;
    visit.server.accounts.sign_out(&me.id, visit.field("key"))?;
    Ok(go("/account"))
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
