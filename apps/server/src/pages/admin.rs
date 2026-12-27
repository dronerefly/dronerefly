//! The libraries and their members, for those who manage them, and the accounts, for administrators.

use maud::{html, Html};

use super::entry::means;
use super::{day, go, Shown, Stop, Visit};
use crate::accounts::{Account, Role};

/// Asks again before what can't be undone
fn sure(label: &str, why: &str, fields: Html) -> Html {
    html! {
        details {
            summary { (label) "…" }
            form method="post" {
                (fields)
                p { (why) }
                button.danger { (label) }
            }
        }
    }
}

fn hidden(fields: &[(&str, &str)]) -> Html {
    html! {
        @for (name, value) in fields {
            input type="hidden" name=(name) value=(value);
        }
    }
}

fn roles(chosen: Role) -> Html {
    html! {
        @for role in Role::ALL {
            option value=(role.name()) selected[role == chosen] { (role.title()) }
        }
    }
}

/// The same, with what each may do
fn roles_told(chosen: Role) -> Html {
    html! {
        @for role in Role::ALL {
            option value=(role.name()) selected[role == chosen] {
                (role.title()) ": " (means(role))
            }
        }
    }
}

/// A link to pass on, shown this once
fn link(visit: &Visit, title: &str, me: &Account, path: &str, how: &str, back: &str) -> Shown {
    let link = format!("{}{path}", visit.origin());
    let body = html! {
        p { (how) }
        p { input.link readonly value=(link) aria-label="Link"; }
        p.weak { "It works once, and isn't shown again." }
        p { a href=(back) { "Done" } }
    };
    Ok(super::show(title, Some(me), body))
}

/// The libraries someone manages, by id and name
fn managed(visit: &Visit, me: &Account) -> Result<Vec<(String, String)>, Stop> {
    let mut libraries = visit.server.library_names();
    if !me.admin {
        let roles = visit.server.accounts.libraries_of(&me.id)?;
        libraries.retain(|(id, _)| roles.contains(&(id.clone(), Role::Owner)));
    }
    Ok(libraries)
}

pub fn show(visit: &Visit) -> Shown {
    let (me, _) = visit.me()?;
    let libraries = managed(visit, &me)?;
    let accounts = match me.admin {
        true => visit.server.accounts.all()?,
        false => Vec::new(),
    };
    let body = html! {
        @if libraries.is_empty() {
            p.weak { "You manage none. Those shared with you are in your account." }
        } @else {
            ul.rows {
                @for (id, name) in &libraries {
                    li { div.what { a href={ "/admin/library/" (id) } { (name) } } }
                }
            }
        }
        @if me.admin {
            form.line method="post" action="/admin/create" {
                label {
                    span { "New library" }
                    input name="name" required maxlength="64" placeholder="Name";
                }
                button { "Make" }
            }
            h2 { "Accounts" }
            p.weak { "To add someone, invite them to a library." }
            ul.rows {
                @for account in &accounts {
                    li { (one_account(account, &me)) }
                }
            }
        }
    };
    Ok(super::show("Libraries", Some(&me), body))
}

fn one_account(account: &Account, me: &Account) -> Html {
    let does = |action: &str, label: &str| {
        html! {
            form method="post" action="/admin/account" {
                (hidden(&[("account", &account.id), ("action", action)]))
                button { (label) }
            }
        }
    };
    let what = match (account.admin, account.blocked) {
        (_, true) => "Blocked",
        (true, false) => "Administrator",
        (false, false) => "",
    };
    html! {
        div.what { (account.name) @if !what.is_empty() { span.weak { (what) } } }
        details {
            summary { "Change" }
            div.line {
                @if account.id != me.id { (does("password", "Link for a new password")) }
                @if account.admin { (does("member", "Take administration away")) }
                @else { (does("admin", "Make administrator")) }
                @if account.blocked { (does("unblock", "Unblock")) }
                @else if account.id != me.id { (does("block", "Block")) }
            }
        }
        @if account.id != me.id {
            details {
                summary { "Remove…" }
                form method="post" action="/admin/account" {
                    (hidden(&[("account", &account.id), ("action", "remove")]))
                    p { "They are signed out at once. Their flights stay in the libraries." }
                    button.danger { "Remove " (account.name) }
                }
            }
        }
    }
}

fn admin(visit: &Visit) -> Result<Account, Stop> {
    let (me, _) = visit.me()?;
    match me.admin {
        true => Ok(me),
        false => Err(Stop::NotThere),
    }
}

/// Makes a library, owned by the one who makes it
pub fn create(visit: &Visit) -> Shown {
    let me = admin(visit)?;
    let id = visit.server.create_library(visit.field("name"))?;
    let accounts = &visit.server.accounts;
    accounts.set_role(&id, &me.id, Some(Role::Owner))?;
    Ok(go(&format!("/admin/library/{id}")))
}

pub fn account(visit: &Visit) -> Shown {
    let me = admin(visit)?;
    let accounts = &visit.server.accounts;
    let account = accounts.account(visit.field("account"))?;
    let account = account.ok_or(Stop::NotThere)?;
    let id = account.id.as_str();
    match visit.field("action") {
        "admin" => accounts.set_admin(id, true)?,
        "member" => accounts.set_admin(id, false)?,
        "block" => accounts.set_blocked(id, true)?,
        "unblock" => accounts.set_blocked(id, false)?,
        "remove" => accounts.remove(id)?,
        "password" => {
            let token = accounts.reset_password(Some(&me.id), id)?;
            let how = format!("Give this link to {}, within a day:", account.name);
            let path = format!("/password/{token}");
            return link(visit, "A new password", &me, &path, &how, "/admin");
        }
        _ => return Err(Stop::NotThere),
    }
    Ok(go("/admin"))
}

/// The library of a page, for someone who manages it: its id and its name
fn of_page(visit: &Visit) -> Result<(Account, String, String), Stop> {
    let (me, _) = visit.me()?;
    let id = visit.part("library");
    let library = managed(visit, &me)?.into_iter().find(|(one, _)| one == id);
    let (id, name) = library.ok_or(Stop::NotThere)?;
    Ok((me, id, name))
}

pub fn library(visit: &Visit) -> Shown {
    let (me, id, name) = of_page(visit)?;
    let accounts = &visit.server.accounts;
    let members = accounts.members(&id)?;
    let invitations = accounts.invitations(&id)?;
    // An administrator knows all the accounts, an owner those of their library only
    let others: Vec<Account> = match me.admin {
        true => {
            let mut all = accounts.all()?;
            all.retain(|one| !members.iter().any(|(member, _)| member.id == one.id));
            all
        }
        false => Vec::new(),
    };
    let body = html! {
        h2 { "Members" }
        ul.rows {
            @for (member, role) in &members {
                li {
                    div.what {
                        (member.name)
                        span.weak {
                            @if member.blocked { "Blocked, " }
                            (means(*role))
                        }
                    }
                    form.line method="post" {
                        (hidden(&[("action", "role"), ("account", &member.id)]))
                        select name="role" aria-label={ "Role of " (member.name) } { (roles(*role)) }
                        button { "Save" }
                    }
                    (sure(
                        "Remove from the library",
                        "They won't see this library any more. Their flights stay in it.",
                        hidden(&[("action", "leave"), ("account", &member.id)]),
                    ))
                }
            }
        }
        h2 { "Invite someone" }
        p.weak { "You get a link to pass on, by the means you like. It lasts 7 days." }
        form.line method="post" {
            (hidden(&[("action", "invite")]))
            label { span { "Role" } select name="role" { (roles_told(Role::Contributor)) } }
            button.main { "Make a link" }
        }
        @if !invitations.is_empty() {
            ul.rows {
                @for one in &invitations {
                    li {
                        div.what {
                            "Invitation for one " (one.role.name())
                            span.weak { "Until " (day(one.expires_at)) }
                        }
                        form method="post" {
                            (hidden(&[("action", "cancel"), ("key", &one.key)]))
                            button { "Cancel" }
                        }
                    }
                }
            }
        }
        @if !others.is_empty() {
            h2 { "Add an account of this server" }
            form.line method="post" {
                (hidden(&[("action", "add")]))
                select name="account" aria-label="Account" {
                    @for one in &others { option value=(one.id) { (one.name) } }
                }
                select name="role" aria-label="Role" { (roles(Role::Contributor)) }
                button { "Add" }
            }
        }
        h2 { "Name of the library" }
        form.line method="post" {
            (hidden(&[("action", "rename")]))
            label { input name="name" required maxlength="64" value=(name) aria-label="Name"; }
            button { "Rename" }
        }
    };
    Ok(super::show(&name, Some(&me), body))
}

pub fn change(visit: &Visit) -> Shown {
    let (me, id, name) = of_page(visit)?;
    let accounts = &visit.server.accounts;
    let back = format!("/admin/library/{id}");
    let account = visit.field("account");
    let role = || Role::of(visit.field("role")).ok_or(Stop::NotThere);
    let is_member = || match accounts.role(&id, account)? {
        Some(_) => Ok(()),
        None => Err(Stop::NotThere),
    };
    match visit.field("action") {
        "role" => {
            is_member()?;
            accounts.set_role(&id, account, Some(role()?))?;
        }
        "leave" => {
            is_member()?;
            accounts.set_role(&id, account, None)?;
        }
        "add" => {
            admin(visit)?;
            accounts.account(account)?.ok_or(Stop::NotThere)?;
            accounts.set_role(&id, account, Some(role()?))?;
        }
        "cancel" => accounts.cancel_invitation(&id, visit.field("key"))?,
        "rename" => {
            let name = crate::accounts::name(visit.field("name"))?;
            let library = visit.server.library(&id).ok_or(Stop::NotThere)?;
            let renamed = library.rename(&name);
            renamed.map_err(|error| Stop::Failed(error.to_string()))?;
        }
        "invite" => {
            let role = role()?;
            let token = accounts.invite(&me.id, &id, role)?;
            let how = format!(
                "Give this link to the one you invite to {name} as {}, within 7 days:",
                role.name()
            );
            let path = format!("/invite/{token}");
            return link(visit, "Invitation", &me, &path, &how, &back);
        }
        _ => return Err(Stop::NotThere),
    }
    // Someone who gave their own role up doesn't manage it any more
    match of_page(visit) {
        Ok(_) => Ok(go(&back)),
        Err(_) => Ok(go("/account")),
    }
}
