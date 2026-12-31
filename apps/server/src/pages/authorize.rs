//! An app asks to sign in: see [`crate::oauth`].

use maud::html;

use super::shell::{card_to, icon, Icon};
use super::{go, Shown, Stop, Visit};
use crate::oauth::Request;

fn request(visit: &Visit) -> Result<Request, Stop> {
    let request = Request::read(&visit.query, &visit.headers, &visit.server.now().web_apps);
    request.map_err(|why| Stop::Told(why.into()))
}

pub fn ask(visit: &Visit) -> Shown {
    let request = request(visit)?;
    let me = visit.me()?;
    let body = html! {
        p.weak { "Only continue if you just requested this." }
        div.told {
            (icon(Icon::Device))
            span {
                b { (request.device) }
                span.weak { "This device will have access to your libraries as " (me.account.name) ", until you sign \
                                                                                 out." }
            }
        }
        form method="post" {
            button.button.main.wide name="answer" value="yes" { "Sign in" }
            button.button.wide name="answer" value="no" { "Cancel" }
        }
    };
    // Browsers hold a form to its policy where it is sent on to too
    let name = &visit.server.now().name;
    let page = card_to(name, "Sign in this device?", body, &request.origin());
    Ok(page)
}

pub fn answer(visit: &Visit) -> Shown {
    let request = request(visit)?;
    let me = visit.me()?;
    Ok(go(&match visit.field("answer") {
        "yes" => request.answer("code", &visit.server.grants.give(&me.account.id, &request)),
        _ => request.answer("error", "access_denied"),
    }))
}
