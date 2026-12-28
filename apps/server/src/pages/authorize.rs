//! An app asks to sign in: see [`crate::oauth`].

use maud::html;

use super::{go, show_to, Shown, Stop, Visit};
use crate::oauth::Request;

fn request(visit: &Visit) -> Result<Request, Stop> {
    let request = Request::read(
        &visit.query,
        &visit.headers,
        &visit.server.settings.web_apps,
    );
    request.map_err(|why| Stop::Told(why.into()))
}

pub fn ask(visit: &Visit) -> Shown {
    let request = request(visit)?;
    let (me, _) = visit.me()?;
    let body = html! {
        p { strong { (request.device) } }
        p {
            "It will open your libraries as " strong { (me.name) }
            ", until you sign it out. Say yes only if you have just asked for it."
        }
        form method="post" {
            div.line {
                button.main name="answer" value="yes" { "Sign in" }
                button name="answer" value="no" { "Cancel" }
            }
        }
    };
    // Browsers hold a form to its policy where it is sent on to too
    let page = show_to("Sign in this device?", Some(&me), body, &request.origin());
    Ok(page)
}

pub fn answer(visit: &Visit) -> Shown {
    let request = request(visit)?;
    let (me, _) = visit.me()?;
    Ok(go(&match visit.field("answer") {
        "yes" => request.answer("code", &visit.server.grants.give(&me.id, &request)),
        _ => request.answer("error", "access_denied"),
    }))
}
