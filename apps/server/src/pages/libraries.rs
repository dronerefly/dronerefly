//! The libraries, for their members, and what their owners change in them.

use maud::{html, Html};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};

use super::shell::{
    choices, count, day, dialog, ends, face, frame, hidden, icon, number, role_form, sure, At,
    Head, Icon,
};
use super::{go, local, Me, Shown, Stop, Visit};
use crate::accounts::{name, Account, Refusal, Role};
use dronerefly_library::LibraryInfo;

/// What a role lets one do, said to them
pub fn lets_you(role: Role) -> &'static str {
    match role {
        Role::Reader => "You can view all flights.",
        Role::Contributor => "You can add flights and edit your own.",
        Role::Editor => "You can add flights and edit all of them.",
        Role::Owner => "You have full access and can manage members.",
    }
}

/// "a reader", "an editor"
pub fn a(role: Role) -> String {
    let article = match role {
        Role::Reader | Role::Contributor => "a",
        Role::Editor | Role::Owner => "an",
    };
    format!("{article} {}", role.name())
}

/// Who an invitation is for
pub fn guest() -> Html {
    html! {
        label.field {
            "Who is it for?"
            input name="guest" required maxlength="254" autocomplete="off"
                placeholder="Name or email";
            small { "Helps you identify the invitation. A name is also suggested as their account \
                     name." }
        }
    }
}

/// An address to write to, if it looks like one
pub fn email(guest: &str) -> Option<(&str, &str)> {
    let (user, host) = guest.split_once('@')?;
    let odd = |c: char| c.is_whitespace() || c.is_control() || "@,;<>\"".contains(c);
    (!user.is_empty() && host.contains('.') && !guest.replacen('@', "", 1).contains(odd))
        .then_some((user, host))
}

/// What opens an email that is written already, for the user to send
fn write_to(guest: &str, subject: &str, body: &str) -> String {
    let code = |text: &str| utf8_percent_encode(text, NON_ALPHANUMERIC).to_string();
    let to = email(guest).map(|(user, host)| format!("{}@{}", code(user), code(host)));
    let (to, subject, body) = (to.unwrap_or_default(), code(subject), code(body));
    format!("mailto:{to}?subject={subject}&body={body}")
}

/// A page with a link to pass on, shown this once. `mail` makes the address that opens an email,
/// from the link.
pub fn link(
    visit: &Visit,
    me: &Me,
    at: At,
    path: &str,
    how: &str,
    back: &str,
    mail: Option<&dyn Fn(&str) -> String>,
) -> Shown {
    let link = format!("{}{path}", visit.origin());
    let mail = mail.map(|mail| mail(&link));
    let head = Head {
        at,
        title: "Share this link",
        under: None,
        about: html! { p { (how) } },
        actions: html! {},
    };
    let body = html! {
        div.panel.block {
            input #link readonly value=(link) aria-label="Link";
            p.weak { "This link works once and won't be shown again." }
            div.ends {
                a.button.quiet href=(back) { "Done" }
                @if let Some(mail) = mail { a.button href=(mail) { "Send by email" } }
                button.button.main type="button" data-copy="link" {
                    (icon(Icon::Copy)) span { "Copy link" }
                }
            }
        }
    };
    Ok(frame(visit, me, head, body))
}

pub fn all(visit: &Visit) -> Shown {
    let me = visit.me()?;
    if !me.manages {
        return Ok(go("/manage/account"));
    }
    let accounts = &visit.server.accounts;
    let roles = accounts.libraries_of(&me.account.id)?;
    let mut rows = Vec::new();
    for library in visit.server.library_infos() {
        let role = roles.iter().find(|(id, _)| *id == library.id);
        let role = role.map(|(_, role)| *role);
        if me.account.admin || role == Some(Role::Owner) {
            let members = accounts.members(&library.id)?.len() as u64;
            rows.push((library, role, members));
        }
    }
    let head = Head {
        at: At::Libraries,
        title: "Libraries",
        under: None,
        about: html! { p { "Manage members, invitations and settings." } },
        actions: html! {
            @if me.account.admin {
                button.button type="button" popovertarget="new" {
                    (icon(Icon::Plus)) "New library"
                }
            }
        },
    };
    let body = html! {
        @if rows.is_empty() {
            p.panel.block.weak {
                "No libraries yet. Create the first one."
            }
        } @else {
            div.panel.libraries {
                div.row.cols.caps {
                    span { "Name" } span { "Your role" } span { "Flights" } span { "Members" } span {}
                }
                @for (library, role, members) in &rows {
                    a.row href={ "/manage/libraries/" (library.id) } {
                        (one(library, *role, *members)) (icon(Icon::Right))
                    }
                }
            }
        }
        @if me.account.admin { (new_library()) }
    };
    Ok(frame(visit, &me, head, body))
}

fn one(library: &LibraryInfo, role: Option<Role>, members: u64) -> Html {
    let flights = library.count.unwrap_or_default();
    let title = role.map_or("Not a member", Role::title);
    html! {
        span.who {
            span.face { (icon(Icon::Library)) }
            span {
                b { (library.name) }
                span.weak.on-desk {
                    (role.map_or("You manage this library as an administrator.", lets_you))
                }
                span.weak.on-phone {
                    (title) ", " (count(flights, "flight")) ", " (count(members, "member"))
                }
            }
        }
        span.on-desk { (title) }
        span.num.on-desk { (number(flights)) }
        span.num.on-desk { (number(members)) }
    }
}

fn new_library() -> Html {
    let body = html! {
        p.weak { "You'll be the owner and can invite others afterwards." }
        form method="post" {
            label.field { "Name" input name="name" required maxlength="64" autofocus; }
            (ends("new", html! { button.button.main { "Create library" } }))
        }
    };
    dialog("new", "New library", body)
}

/// Makes a library, owned by the one who makes it
pub fn make(visit: &Visit, me: &Me) -> Result<String, Refusal> {
    let id = visit.server.create_library(visit.field("name"))?;
    let accounts = &visit.server.accounts;
    accounts.set_role(&id, &me.account.id, Some(Role::Owner))?;
    Ok(id)
}

pub fn create(visit: &Visit) -> Shown {
    let me = visit.admin()?;
    match make(visit, &me) {
        Ok(id) => {
            let done = Ok("Library created. You can now invite members.".to_owned());
            visit.told(&me, &format!("/manage/libraries/{id}"), done)
        }
        Err(why) => visit.told(&me, "/manage/libraries", Err(why)),
    }
}

/// The library of a page, for someone who manages it
fn of_page(visit: &Visit) -> Result<(Me, LibraryInfo), Stop> {
    let me = visit.me()?;
    let id = visit.part("library");
    let role = visit.server.accounts.role(id, &me.account.id)?;
    if !me.account.admin && role != Some(Role::Owner) {
        return Err(Stop::NotThere);
    }
    let mut libraries = visit.server.library_infos().into_iter();
    let library = libraries.find(|library| library.id == id);
    Ok((me, library.ok_or(Stop::NotThere)?))
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Members,
    Invitations,
    Settings,
}

/// A page of a library, under what they all have
fn tab(visit: &Visit, me: &Me, library: &LibraryInfo, tab: Tab, body: Html) -> Shown {
    let accounts = &visit.server.accounts;
    let members = accounts.members(&library.id)?;
    let invitations = accounts.invitations(&library.id)?.len();
    // An administrator knows all the accounts, an owner those of their library only
    let mut others: Vec<Account> = Vec::new();
    if me.account.admin {
        others = accounts.all()?;
        others.retain(|one| !members.iter().any(|(member, _)| member.id == one.id));
    }
    let to = format!("/manage/libraries/{}", library.id);
    let tabs = [
        (Tab::Members, "", "Members", members.len()),
        (Tab::Invitations, "/invitations", "Invitations", invitations),
        (Tab::Settings, "/settings", "Settings", 0),
    ];
    let head = Head {
        at: At::Libraries,
        title: &library.name,
        under: Some(("/manage/libraries", "Libraries")),
        about: html! {
            p {
                (count(library.count.unwrap_or_default(), "flight")) ", "
                (count(members.len() as u64, "member"))
            }
        },
        actions: html! {
            @if !others.is_empty() {
                button.button type="button" popovertarget="add" { "Add account" }
            }
            button.button.main type="button" popovertarget="invite" {
                (icon(Icon::Plus)) "Invite people"
            }
        },
    };
    let invite = html! {
        p.weak { "Creates an invitation link, valid for 7 days." }
        form method="post" action=(to) {
            (hidden(&[("action", "invite")]))
            (guest())
            (choices(Role::Contributor))
            (ends("invite", html! { button.button.main { "Create link" } }))
        }
    };
    let add = html! {
        p.weak { "For people who already have an account on this server." }
        form method="post" action=(to) {
            (hidden(&[("action", "add")]))
            label.field {
                "Account"
                select name="account" {
                    @for one in &others { option value=(one.id) { (one.name) } }
                }
            }
            (choices(Role::Contributor))
            (ends("add", html! { button.button.main { "Add" } }))
        }
    };
    let body = html! {
        nav.tabs aria-label="Library" {
            @for (one, path, label, count) in tabs {
                a href={ (to) (path) } aria-current=[(one == tab).then_some("page")] {
                    (label) @if count > 0 { small { (count) } }
                }
            }
        }
        (body)
        (dialog("invite", &format!("Invite to {}", library.name), invite))
        @if !others.is_empty() {
            (dialog("add", &format!("Add to {}", library.name), add))
        }
    };
    Ok(frame(visit, me, head, body))
}

pub fn members(visit: &Visit) -> Shown {
    let (me, library) = of_page(visit)?;
    let members = visit.server.accounts.members(&library.id)?;
    let body = html! {
        @if members.is_empty() {
            p.panel.block.weak { "No members yet." }
        } @else {
            div.panel.members {
                div.row.cols.caps { span { "Name" } span { "Role" } span {} }
                @for (member, role) in &members {
                    (one_member(&me, &library, member, *role))
                }
            }
        }
    };
    tab(visit, &me, &library, Tab::Members, body)
}

/// The window before an owner gives their own role up
const OWN_ROLE: &str = "own-role";

fn one_member(me: &Me, library: &LibraryInfo, member: &Account, role: Role) -> Html {
    let own = member.id == me.account.id;
    // An administrator manages it whatever their role is
    let asks_role = own && !me.account.admin;
    let asks = format!("remove-{}", member.id);
    let title = match own {
        true => format!("Leave {}?", library.name),
        false => format!("Remove {}?", member.name),
    };
    let why = match own {
        true => "You'll lose access to this library. Your flights will remain in the library.",
        false => "They'll lose access to this library. Their flights will remain in the library.",
    };
    html! {
        div.row {
            span.who {
                (face(&member.name))
                span {
                    b {
                        @if me.account.admin {
                            a href={ "/manage/people/" (member.id) } { (member.name) }
                        } @else { (member.name) }
                        @if own { span.tag { "You" } }
                        @if member.blocked { span.tag.bad { "Blocked" } }
                    }
                }
            }
            (role_form(
                &format!("Role of {}", member.name),
                Some(role),
                false,
                asks_role.then_some(OWN_ROLE),
                hidden(&[("action", "role"), ("account", &member.id)]),
            ))
            @if asks_role {
                (dialog(OWN_ROLE, "Change your own role?", html! {
                    p.weak {
                        "You'll no longer be able to manage this library. Only another owner or \
                         an administrator can restore your role."
                    }
                    (ends(OWN_ROLE, html! {
                        button.button.danger form={ (OWN_ROLE) "-form" } data-sure { "Change role" }
                    }))
                }))
            }
            button.button.quiet.only type="button" popovertarget=(asks)
                aria-label={ "Remove " (member.name) " from the library" }
                title="Remove from the library" { (icon(Icon::Out)) }
            (sure(
                &asks,
                &title,
                why,
                if own { "Leave" } else { "Remove" },
                &[("action", "leave"), ("account", &member.id)],
            ))
        }
    }
}

pub fn invitations(visit: &Visit) -> Shown {
    let (me, library) = of_page(visit)?;
    let invitations = visit.server.accounts.invitations(&library.id)?;
    let body = html! {
        @if invitations.is_empty() {
            p.panel.block.weak { "No pending invitations." }
        } @else {
            p.weak.over { "Pending invitations. Each link can be used once." }
            div.panel {
                @for one in &invitations {
                    div.row.ends-with {
                        span.who {
                            span.face { (icon(Icon::Person)) }
                            span {
                                b { (one.guest.as_deref().unwrap_or("Someone")) }
                                span.weak {
                                    "Invited as " (a(one.role)) ", expires " (day(one.expires_at))
                                }
                            }
                        }
                        form method="post" action={ "/manage/libraries/" (library.id) } {
                            (hidden(&[("action", "cancel"), ("key", &one.key)]))
                            button.button { "Cancel" }
                        }
                    }
                }
            }
        }
    };
    tab(visit, &me, &library, Tab::Invitations, body)
}

pub fn settings(visit: &Visit) -> Shown {
    let (me, library) = of_page(visit)?;
    let body = html! {
        form.panel.block method="post" action={ "/manage/libraries/" (library.id) } {
            (hidden(&[("action", "rename")]))
            label.field {
                "Name"
                input name="name" required maxlength="64" value=(library.name) autocomplete="off";
                small { "Visible to all members" }
            }
            div.ends { button.button.main { "Save" } }
        }
    };
    tab(visit, &me, &library, Tab::Settings, body)
}

pub fn change(visit: &Visit) -> Shown {
    let (me, library) = of_page(visit)?;
    let accounts = &visit.server.accounts;
    let id = library.id.as_str();
    let mut back = format!("/manage/libraries/{id}");
    let role = || Role::of(visit.field("role")).ok_or(Stop::NotThere);
    let account = || -> Result<Account, Stop> {
        let account = accounts.account(visit.field("account"))?;
        account.ok_or(Stop::NotThere)
    };
    let member = || -> Result<Account, Stop> {
        let account = account()?;
        let role = accounts.role(id, &account.id)?;
        role.map(|_| account).ok_or(Stop::NotThere)
    };
    let done = match visit.field("action") {
        "role" => {
            let (member, role) = (member()?, role()?);
            let set = accounts.set_role(id, &member.id, Some(role));
            set.map(|()| match member.id == me.account.id {
                true => format!("You are now {}.", a(role)),
                false => format!("{} is now {}.", member.name, a(role)),
            })
        }
        "leave" => {
            let member = member()?;
            let set = accounts.set_role(id, &member.id, None);
            set.map(|()| match member.id == me.account.id {
                true => format!("You left {}.", library.name),
                false => format!("{} was removed from the library.", member.name),
            })
        }
        "add" => {
            visit.admin()?;
            let (account, role) = (account()?, role()?);
            let set = accounts.set_role(id, &account.id, Some(role));
            set.map(|()| format!("{} is now {}.", account.name, a(role)))
        }
        "cancel" => {
            back += "/invitations";
            let cancelled = accounts.cancel_invitation(id, visit.field("key"));
            cancelled.map(|()| "Invitation canceled.".to_owned())
        }
        "rename" => {
            back += "/settings";
            name(visit.field("name")).and_then(|name| {
                let library = visit.server.library(id);
                let library =
                    library.ok_or_else(|| Refusal::Failed("the library isn't open".into()))?;
                let renamed = library.rename(&name);
                renamed.map_err(|error| Refusal::Failed(error.to_string()))?;
                Ok(format!("Library renamed to {name}."))
            })
        }
        "invite" => {
            // The first start goes on to the app
            back = match local(visit.field("next")) {
                Some(next) => next.to_owned(),
                None => back + "/invitations",
            };
            return invite(visit, &me, &library, role()?, At::Libraries, &back);
        }
        _ => return Err(Stop::NotThere),
    };
    // Someone who gave their own role up doesn't manage it any more
    let manages = of_page(visit).is_ok();
    visit.told(&me, if manages { &back } else { "/manage/libraries" }, done)
}

/// Makes an invitation, and shows its link
pub fn invite(
    visit: &Visit,
    me: &Me,
    library: &LibraryInfo,
    role: Role,
    at: At,
    back: &str,
) -> Shown {
    let accounts = &visit.server.accounts;
    let guest = visit.field("guest").trim();
    let token = accounts.invite(&me.account.id, &library.id, role, guest)?;
    let (name, role) = (&library.name, a(role));
    let how = format!("Invites {guest} to join {name} as {role}. Valid for 7 days.");
    let mail = |link: &str| {
        let body = format!(
            "Hello,\r\n\r\nYou're invited to join {name}, where we share our drone \
             flights:\r\n\r\n{link}\r\n\r\nThis link works once and expires in 7 \
             days.\r\n\r\n{}\r\n",
            me.account.name
        );
        write_to(guest, &format!("Join {name}"), &body)
    };
    let path = format!("/invite/{token}");
    link(visit, me, at, &path, &how, back, Some(&mail))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_email_is_written_to_an_address_alone() {
        assert_eq!(
            write_to("paul@club.example", "Join A & B", "Hi,\r\nyes"),
            "mailto:paul@club%2Eexample?subject=Join%20A%20%26%20B&body=Hi%2C%0D%0Ayes"
        );
        for name in [
            "Paul",
            "Paul @ club.example",
            "a@b",
            "@club.example",
            "a@b.c,d@e.f",
        ] {
            assert!(write_to(name, "", "").starts_with("mailto:?"), "{name}");
        }
    }
}
