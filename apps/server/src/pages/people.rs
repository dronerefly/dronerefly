//! The accounts of the server, for its administrators.

use maud::{html, Html};

use super::libraries::{a, guest, invite, link};
use super::shell::{
    ago, choices, dialog, ends, face, frame, hidden, icon, role_form, sure, At, Head, Icon,
};
use super::{Shown, Stop, Visit};
use crate::accounts::{Account, Role};

fn tags(account: &Account, own: bool) -> Html {
    html! {
        @if own { span.tag { "You" } }
        @if account.admin { span.tag { "Administrator" } }
        @if account.blocked { span.tag.bad { "Blocked" } }
    }
}

pub fn all(visit: &Visit) -> Shown {
    let me = visit.admin()?;
    let accounts = &visit.server.accounts;
    let libraries = visit.server.library_infos();
    let mut seen = accounts.last_seen()?;
    let mut rows = Vec::new();
    for account in accounts.all()? {
        let roles = accounts.libraries_of(&account.id)?;
        let theirs = libraries
            .iter()
            .filter(|library| roles.iter().any(|(id, _)| *id == library.id));
        let names: Vec<&str> = theirs.map(|library| library.name.as_str()).collect();
        let names = match names.is_empty() {
            true => "No library".to_owned(),
            false => names.join(", "),
        };
        let seen = seen.remove(&account.id);
        rows.push((account, names, seen.map_or("Signed out".to_owned(), ago)));
    }
    let head = Head {
        at: At::People,
        title: "People",
        under: None,
        about: html! { p { "Everyone with an account on this server." } },
        actions: html! {
            @if !libraries.is_empty() {
                button.button.main type="button" popovertarget="invite" {
                    (icon(Icon::Plus)) "Invite people"
                }
            }
        },
    };
    let form = html! {
        p.weak { "You get a link to send them, good for 7 days." }
        form method="post" {
            (guest())
            label.field {
                "Library"
                select name="library" {
                    @for library in &libraries { option value=(library.id) { (library.name) } }
                }
            }
            (choices(Role::Contributor))
            (ends("invite", html! { button.button.main { "Make the link" } }))
        }
    };
    let body = html! {
        div.panel.people {
            div.row.cols.caps {
                span { "Name" } span { "Libraries" } span { "Last here" } span {}
            }
            @for (account, names, seen) in &rows {
                a.row href={ "/manage/people/" (account.id) } {
                    span.who {
                        (face(&account.name))
                        span {
                            b { (account.name) (tags(account, account.id == me.account.id)) }
                            span.weak.on-phone { (names) }
                        }
                    }
                    span.weak.on-desk { (names) }
                    span.weak.on-desk { (seen) }
                    (icon(Icon::Right))
                }
            }
        }
        @if !libraries.is_empty() { (dialog("invite", "Invite people", form)) }
    };
    Ok(frame(visit, &me, head, body))
}

pub fn invited(visit: &Visit) -> Shown {
    let me = visit.admin()?;
    let role = Role::of(visit.field("role")).ok_or(Stop::NotThere)?;
    let mut libraries = visit.server.library_infos().into_iter();
    let library = libraries.find(|library| library.id == visit.field("library"));
    let library = library.ok_or(Stop::NotThere)?;
    invite(visit, &me, &library, role, At::People, "/manage/people")
}

fn of_page(visit: &Visit) -> Result<Account, Stop> {
    let account = visit.server.accounts.account(visit.part("account"))?;
    account.ok_or(Stop::NotThere)
}

/// Something to do to an account, with what it does
fn act(title: &str, what: &str, button: Html) -> Html {
    html! {
        div.row.ends-with {
            span { b { (title) } span.weak { (what) } }
            (button)
        }
    }
}

pub fn one(visit: &Visit) -> Shown {
    let me = visit.admin()?;
    let account = of_page(visit)?;
    let own = account.id == me.account.id;
    let accounts = &visit.server.accounts;
    let roles = accounts.libraries_of(&account.id)?;
    let libraries = visit.server.library_infos();
    let seen = accounts.last_seen()?.remove(&account.id);
    let invited = accounts.invited(&account.id)?;
    let head = Head {
        at: At::People,
        title: &account.name,
        under: Some(("/manage/people", "People")),
        about: html! {
            p {
                @match seen {
                    Some(at) => { "Last here: " (ago(at).to_lowercase()) },
                    None => "Signed out",
                }
                " " (tags(&account, own))
            }
            @if let Some((guest, by)) = &invited {
                p { "Invited as " (guest) " by " (by) }
            }
        },
        actions: html! {},
    };
    let send = |action: &str, label: &str| {
        html! {
            form method="post" { (hidden(&[("action", action)])) button.button { (label) } }
        }
    };
    let opens = |id: &str, label: &str, danger: bool| {
        html! {
            button.button.danger[danger] type="button" popovertarget=(id) { (label) }
        }
    };
    let body = html! {
        h2 { "Libraries" }
        @if libraries.is_empty() {
            p.panel.block.weak { "This server has none yet." }
        } @else {
            div.panel {
                @for library in &libraries {
                    @let role = roles.iter().find(|(id, _)| *id == library.id).map(|(_, role)| *role);
                    div.row.ends-with {
                        span.who {
                            span.face { (icon(Icon::Library)) }
                            span { b { a href={ "/manage/libraries/" (library.id) } { (library.name) } } }
                        }
                        (role_form(
                            &format!("Role in {}", library.name),
                            role,
                            true,
                            None,
                            hidden(&[("action", "role"), ("library", &library.id)]),
                        ))
                    }
                }
            }
        }
        h2 { "Account" }
        div.panel {
            @if !own {
                (act(
                    "New password",
                    "Makes a link that lets them choose another one. The old one works until then.",
                    send("password", "Make a link"),
                ))
            }
            @if account.admin {
                (act(
                    "Administrator",
                    "Manages the people, all the libraries and the server.",
                    opens("member", "Take away", false),
                ))
            } @else {
                (act(
                    "Not an administrator",
                    "One manages the people, all the libraries and the server.",
                    opens("admin", "Make administrator", false),
                ))
            }
            @if account.blocked {
                (act("Blocked", "They can't sign in.", send("unblock", "Unblock")))
            }
        }
        @if !own {
            h2 { "Take access away" }
            div.panel {
                @if !account.blocked {
                    (act(
                        "Block",
                        "They can't sign in until you unblock them. Their roles are kept.",
                        opens("block", "Block…", true),
                    ))
                }
                (act(
                    "Remove the account",
                    "For good. Their flights stay in the libraries, with their name.",
                    opens("remove", "Remove…", true),
                ))
            }
        }
        (dialog("admin", &format!("Make {} an administrator?", account.name), html! {
            p.weak { "They will manage the people, all the libraries and the server, as you do." }
            form method="post" {
                (hidden(&[("action", "admin")]))
                (ends("admin", html! { button.button.main { "Make administrator" } }))
            }
        }))
        (sure(
            "member",
            "Take administration away?",
            if own { "You won't manage the people nor the server any more. Your roles in the libraries are kept." }
            else { "They won't manage the people nor the server any more. Their roles in the libraries are kept." },
            "Take away",
            &[("action", "member")],
        ))
        @if !own {
            (sure(
                "block",
                &format!("Block {}?", account.name),
                "They are signed out of all their devices at once.",
                "Block",
                &[("action", "block")],
            ))
            (sure(
                "remove",
                &format!("Remove {}?", account.name),
                "They are signed out at once, and this can't be undone. Their flights stay in the libraries.",
                "Remove",
                &[("action", "remove")],
            ))
        }
    };
    Ok(frame(visit, &me, head, body))
}

pub fn change(visit: &Visit) -> Shown {
    let me = visit.admin()?;
    let account = of_page(visit)?;
    let accounts = &visit.server.accounts;
    let (id, name) = (account.id.as_str(), &account.name);
    let mut back = format!("/manage/people/{id}");
    let own = me.account.id == account.id;
    let done = match visit.field("action") {
        "role" => {
            let libraries = visit.server.library_infos();
            let library = libraries
                .iter()
                .find(|library| library.id == visit.field("library"));
            let library = library.ok_or(Stop::NotThere)?;
            let role = match visit.field("role") {
                "" => None,
                role => Some(Role::of(role).ok_or(Stop::NotThere)?),
            };
            let set = accounts.set_role(&library.id, id, role);
            set.map(|()| match role {
                Some(role) => format!("{name} is now {} in {}.", a(role), library.name),
                None => format!("{name} doesn't see {} any more.", library.name),
            })
        }
        "admin" => {
            let set = accounts.set_admin(id, true);
            set.map(|()| format!("{name} is now an administrator."))
        }
        "member" => {
            let set = accounts.set_admin(id, false);
            if own && set.is_ok() {
                back = "/manage/libraries".into();
            }
            set.map(|()| format!("{name} isn't an administrator any more."))
        }
        // Their page doesn't offer it: it would sign them out for good
        "block" | "remove" if own => return Err(Stop::NotThere),
        "block" => {
            let set = accounts.set_blocked(id, true);
            set.map(|()| format!("{name} is blocked."))
        }
        "unblock" => {
            let set = accounts.set_blocked(id, false);
            set.map(|()| format!("{name} can sign in again."))
        }
        "remove" => {
            let removed = accounts.remove(id);
            if removed.is_ok() {
                back = "/manage/people".into();
            }
            removed.map(|()| format!("The account of {name} was removed."))
        }
        "password" => {
            let token = accounts.reset_password(Some(&me.account.id), id)?;
            let how = format!("It lets {name} choose a new password, within a day.");
            let path = format!("/password/{token}");
            return link(visit, &me, At::People, &path, &how, &back, None);
        }
        _ => return Err(Stop::NotThere),
    };
    visit.told(&me, &back, done)
}
