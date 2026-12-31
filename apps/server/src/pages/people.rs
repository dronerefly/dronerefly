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
            true => "No libraries".to_owned(),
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
        p.weak { "Creates an invitation link, valid for 7 days." }
        form method="post" {
            (guest())
            label.field {
                "Library"
                select name="library" {
                    @for library in &libraries { option value=(library.id) { (library.name) } }
                }
            }
            (choices(Role::Contributor))
            (ends("invite", html! { button.button.main { "Create link" } }))
        }
    };
    let body = html! {
        div.panel.people {
            div.row.cols.caps {
                span { "Name" } span { "Libraries" } span { "Last active" } span {}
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
                    Some(at) => { "Last active: " (ago(at).to_lowercase()) },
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
            p.panel.block.weak { "No libraries yet." }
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
                    "Create a link to choose a new password. The current password works until \
                     then.",
                    send("password", "Create link"),
                ))
            }
            @if account.admin {
                (act(
                    "Administrator",
                    "Can manage people, all libraries and the server.",
                    opens("member", "Remove role", false),
                ))
            } @else {
                (act(
                    "Not an administrator",
                    "Administrators can manage people, all libraries and the server.",
                    opens("admin", "Make administrator", false),
                ))
            }
            @if account.blocked {
                (act("Blocked", "This account can't sign in.", send("unblock", "Unblock")))
            }
        }
        @if !own {
            h2 { "Remove access" }
            div.panel {
                @if !account.blocked {
                    (act(
                        "Block",
                        "Prevents signing in until unblocked. Roles are kept.",
                        opens("block", "Block…", true),
                    ))
                }
                (act(
                    "Remove account",
                    "Permanently removes the account. Flights remain in the libraries, with this \
                     person's name.",
                    opens("remove", "Remove…", true),
                ))
            }
        }
        (dialog("admin", &format!("Make {} an administrator?", account.name), html! {
            p.weak { "They'll be able to manage people, all libraries and the server." }
            form method="post" {
                (hidden(&[("action", "admin")]))
                (ends("admin", html! { button.button.main { "Make administrator" } }))
            }
        }))
        (sure(
            "member",
            "Remove administrator role?",
            if own { "You'll no longer be able to manage people or the server. Your library roles \
                      are kept." }
            else { "They'll no longer be able to manage people or the server. Their library roles \
                    are kept." },
            "Remove role",
            &[("action", "member")],
        ))
        @if !own {
            (sure(
                "block",
                &format!("Block {}?", account.name),
                "They'll be signed out of all devices immediately.",
                "Block",
                &[("action", "block")],
            ))
            (sure(
                "remove",
                &format!("Remove {}?", account.name),
                "They'll be signed out immediately. Their flights will remain in the libraries. \
                 This can't be undone.",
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
                None => format!("{name} no longer has access to {}.", library.name),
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
            set.map(|()| format!("{name} is no longer an administrator."))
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
            removed.map(|()| format!("{name}'s account was removed."))
        }
        "password" => {
            let token = accounts.reset_password(Some(&me.account.id), id)?;
            let how = format!("Lets {name} choose a new password. Valid for 24 hours.");
            let path = format!("/password/{token}");
            return link(visit, &me, At::People, &path, &how, &back, None);
        }
        _ => return Err(Stop::NotThere),
    };
    visit.told(&me, &back, done)
}
