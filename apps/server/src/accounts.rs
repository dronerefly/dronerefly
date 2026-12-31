//! Who may ask what: the accounts, their role in each library, their devices and the links they were
//! given, in `server.db`.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dronerefly_library::Rights;
use dronerefly_library_local::Actor;
use jiff::Timestamp;
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Row, Transaction};

use crate::{backup, secret};

const SCHEMA: &str = include_str!("schema.sql");
/// Those chosen in the pages: see [`crate::settings`]
const SETTINGS: &str = "CREATE TABLE settings (
    name         TEXT    PRIMARY KEY,
    value        TEXT    NOT NULL
) WITHOUT ROWID;";
/// Who an invitation is for, as the one who made it wrote it, and what is kept of it once used
const GUESTS: &str = "ALTER TABLE links ADD COLUMN guest TEXT;
ALTER TABLE accounts ADD COLUMN invited_as TEXT;
ALTER TABLE accounts ADD COLUMN invited_by TEXT;";

/// What came to the tables of [`SCHEMA`] since, each a version
const CHANGES: [&str; 2] = [SETTINGS, GUESTS];
/// Version of the tables, the `user_version` of the database
const VERSION: i64 = 1 + CHANGES.len() as i64;

const HOUR: i64 = 3600 * 1000;
const DAY: i64 = 24 * HOUR;
/// How long a device stays signed in without being used
const SESSION: i64 = 90 * DAY;
const INVITATION: i64 = 7 * DAY;
const NEW_PASSWORD: i64 = DAY;

pub const MIN_PASSWORD: usize = 10;
/// More would be work for the server, and no safer
const MAX_PASSWORD: usize = 256;
const MAX_NAME: usize = 64;
/// An email may be long
const MAX_GUEST: usize = 254;

/// Why something wasn't done, to be shown
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    Told(String),
    /// The database doesn't work: told in the log of the server alone
    Failed(String),
}

impl Refusal {
    pub fn told<T>(why: impl Into<String>) -> Result<T, Refusal> {
        Err(Refusal::Told(why.into()))
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Told(why) | Refusal::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<rusqlite::Error> for Refusal {
    fn from(error: rusqlite::Error) -> Self {
        Refusal::Failed(format!("server.db: {error}"))
    }
}

type Result<T, E = Refusal> = std::result::Result<T, E>;

/// What a member can do in a library, from the least to the most
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Reader,
    Contributor,
    Editor,
    Owner,
}

impl Role {
    pub const ALL: [Role; 4] = [Role::Reader, Role::Contributor, Role::Editor, Role::Owner];

    pub fn name(self) -> &'static str {
        match self {
            Role::Reader => "reader",
            Role::Contributor => "contributor",
            Role::Editor => "editor",
            Role::Owner => "owner",
        }
    }

    /// As a label
    pub fn title(self) -> &'static str {
        match self {
            Role::Reader => "Reader",
            Role::Contributor => "Contributor",
            Role::Editor => "Editor",
            Role::Owner => "Owner",
        }
    }

    pub fn of(name: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|role| role.name() == name)
    }

    pub fn can(self) -> Rights {
        let none = Rights::default();
        match self {
            Role::Reader => none,
            Role::Contributor => Rights {
                add: true,
                edit_own: true,
                delete_own: true,
                ..none
            },
            Role::Editor => Rights {
                purge: false,
                ..Rights::ALL
            },
            Role::Owner => Rights::ALL,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub id: String,
    /// Shown beside the flights they add
    pub name: String,
    pub admin: bool,
    pub blocked: bool,
}

impl Account {
    const COLUMNS: &'static str = "a.id, a.name, a.admin, a.blocked";

    /// Them in a library where they have this role
    pub fn with(&self, role: Role) -> Actor {
        Actor {
            id: Some(self.id.clone()),
            name: Some(self.name.clone()),
            can: role.can(),
        }
    }

    fn read(row: &Row) -> rusqlite::Result<Account> {
        Ok(Account {
            id: row.get(0)?,
            name: row.get(1)?,
            admin: row.get(2)?,
            blocked: row.get(3)?,
        })
    }
}

/// A device signed in
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// The hash of its token
    pub key: String,
    pub device: String,
    pub created_at: Timestamp,
    pub used_at: Timestamp,
}

/// What a link gives to the one who has it
#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    Invite {
        library: String,
        role: Role,
        /// The name of who made it
        by: Option<String>,
        /// Who it is for
        guest: Option<String>,
    },
    /// A new password for this account
    Password { account: Account },
}

/// An invitation that waits for its guest
#[derive(Debug, Clone, PartialEq)]
pub struct Invitation {
    /// The hash of its token
    pub key: String,
    /// Who it is for: none in those made before they told it
    pub guest: Option<String>,
    pub role: Role,
    pub expires_at: Timestamp,
}

/// Who an account made from an invitation is
pub struct NewAccount<'a> {
    pub name: &'a str,
    /// The hash of the password: see [`secret::hash_password`]
    pub password: &'a str,
}

pub struct Accounts {
    db: Mutex<Connection>,
    /// Where its copies of each day go
    backups: Option<PathBuf>,
}

impl Accounts {
    pub fn open(path: &Path) -> Result<Accounts> {
        let db = Connection::open(path)?;
        private(path)?;
        let backups = path.with_file_name("backups");
        // As it was before its tables change
        let version = db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?;
        if (1..VERSION).contains(&version) {
            backup::copy_daily(&db, &backups)?;
        }
        Ok(Accounts {
            backups: Some(backups),
            ..Self::with(db)?
        })
    }

    fn with(db: Connection) -> Result<Accounts> {
        // The command line may write while the server runs
        db.busy_timeout(Duration::from_secs(5))?;
        db.pragma_update(None, "foreign_keys", true)?;
        match db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))? {
            VERSION => {}
            old @ 0..VERSION => {
                let (first, changes) = match old {
                    0 => (SCHEMA, &CHANGES[..]),
                    old => ("", &CHANGES[old as usize - 1..]),
                };
                let changes = changes.join("\n");
                db.execute_batch(&format!(
                    "BEGIN IMMEDIATE;\n{first}\n{changes}\nPRAGMA user_version = {VERSION};\nCOMMIT;"
                ))?;
            }
            _ => {
                let newer = "server.db requires a newer version of the server";
                return Err(Refusal::Failed(newer.into()));
            }
        }
        Ok(Accounts {
            db: Mutex::new(db),
            backups: None,
        })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<T>(&self, change: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut db = self.db();
        if let Some(backups) = &self.backups {
            // The change matters more than its backup
            if let Err(error) = backup::copy_daily(&db, backups) {
                eprintln!("couldn't back up server.db today: {error}");
            }
        }
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let done = change(&tx)?;
        tx.commit()?;
        Ok(done)
    }

    /// Copies them all to a file, in place of the one that is there
    pub fn copy_to(&self, to: &Path) -> Result<()> {
        backup::copy_accounts(&self.db(), to)
    }

    // Accounts

    /// Nobody can sign in yet: the server is to be set up
    pub fn is_empty(&self) -> Result<bool> {
        let none = "SELECT NOT EXISTS (SELECT 1 FROM accounts)";
        Ok(self.db().query_row(none, [], |row| row.get(0))?)
    }

    pub fn all(&self) -> Result<Vec<Account>> {
        let columns = Account::COLUMNS;
        let db = self.db();
        let mut all = db.prepare(&format!(
            "SELECT {columns} FROM accounts a ORDER BY a.folded"
        ))?;
        let all = all.query_map([], Account::read)?;
        Ok(all.collect::<Result<_, _>>()?)
    }

    pub fn account(&self, id: &str) -> Result<Option<Account>> {
        account_of(&self.db(), id)
    }

    /// The account of a name, and the hash of its password
    pub fn by_name(&self, name: &str) -> Result<Option<(Account, String)>> {
        let columns = Account::COLUMNS;
        let query = format!("SELECT {columns}, a.password FROM accounts a WHERE a.folded = ?1");
        let folded = name.trim().to_lowercase();
        let found = self.db().query_row(&query, [folded], |row| {
            Ok((Account::read(row)?, row.get(4)?))
        });
        Ok(found.optional()?)
    }

    /// Makes the first account, an administrator that owns these libraries
    pub fn set_up(&self, new: &NewAccount, libraries: &[String]) -> Result<Account> {
        self.change(|tx| {
            let there = tx.query_row("SELECT count(*) FROM accounts", [], |row| {
                row.get::<_, i64>(0)
            });
            if there? != 0 {
                return Refusal::told("This server is already set up.");
            }
            let account = insert(tx, new, true)?;
            for library in libraries {
                join(tx, library, &account.id, Role::Owner)?;
            }
            Ok(account)
        })
    }

    pub fn set_admin(&self, id: &str, admin: bool) -> Result<()> {
        self.with_an_admin(|tx| {
            tx.execute(
                "UPDATE accounts SET admin = ?2 WHERE id = ?1",
                params![id, admin],
            )?;
            Ok(())
        })
    }

    /// Someone blocked is signed out at once, and can't sign in
    pub fn set_blocked(&self, id: &str, blocked: bool) -> Result<()> {
        self.with_an_admin(|tx| {
            tx.execute(
                "UPDATE accounts SET blocked = ?2 WHERE id = ?1",
                params![id, blocked],
            )?;
            if blocked {
                tx.execute("DELETE FROM sessions WHERE account = ?1", [id])?;
            }
            Ok(())
        })
    }

    /// Its flights stay in the libraries, with its name
    pub fn remove(&self, id: &str) -> Result<()> {
        self.with_an_admin(|tx| {
            tx.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// A change that must leave someone to manage the server
    fn with_an_admin(&self, change: impl FnOnce(&Transaction) -> Result<()>) -> Result<()> {
        self.change(|tx| {
            change(tx)?;
            let left = "SELECT EXISTS (SELECT 1 FROM accounts WHERE admin AND NOT blocked)";
            match tx.query_row(left, [], |row| row.get(0))? {
                true => Ok(()),
                false => Refusal::told(
                    "This is the only administrator. Make someone else an \
                                        administrator first.",
                ),
            }
        })
    }

    /// Changes a password, which signs out all the other devices
    pub fn set_password(&self, id: &str, hash: &str, but: Option<&str>) -> Result<()> {
        self.change(|tx| new_password(tx, id, hash, but))
    }

    // Devices

    /// Signs a device in, and gives its token
    pub fn sign_in(&self, account: &str, device: &str) -> Result<String> {
        let token = secret::token();
        let device: String = device
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        let device = match device.is_empty() {
            true => "Unknown device".to_owned(),
            false => device,
        };
        self.change(|tx| {
            let now = now();
            tx.execute("DELETE FROM sessions WHERE used_at < ?1", [now - SESSION])?;
            // Not someone blocked since they gave their password
            let made = tx.execute(
                "INSERT INTO sessions (token, account, device, created_at, used_at)
                 SELECT ?1, id, ?3, ?4, ?4 FROM accounts WHERE id = ?2 AND NOT blocked",
                params![secret::hash(&token), account, device, now],
            )?;
            match made {
                0 => Refusal::told("This account can no longer sign in."),
                _ => Ok(token),
            }
        })
    }

    /// The account of a token, and the key of its session
    pub fn of_token(&self, token: &str) -> Result<Option<(Account, String)>> {
        let key = secret::hash(token);
        let (db, now, columns) = (self.db(), now(), Account::COLUMNS);
        let found = db.prepare_cached(&format!(
            "SELECT {columns}, s.used_at FROM sessions s JOIN accounts a ON a.id = s.account
             WHERE s.token = ?1 AND s.used_at >= ?2 AND NOT a.blocked"
        ));
        let found = found?.query_row(params![key, now - SESSION], |row| {
            Ok((Account::read(row)?, row.get::<_, i64>(4)?))
        });
        let Some((account, used_at)) = found.optional()? else {
            return Ok(None);
        };
        // Not a write at each call
        if now - used_at > HOUR {
            db.execute(
                "UPDATE sessions SET used_at = ?2 WHERE token = ?1",
                params![key, now],
            )?;
        }
        Ok(Some((account, key)))
    }

    /// Those of an account, the last used first
    pub fn sessions(&self, account: &str) -> Result<Vec<Session>> {
        let db = self.db();
        let mut sessions = db.prepare(
            "SELECT token, device, created_at, used_at FROM sessions
             WHERE account = ?1 AND used_at >= ?2 ORDER BY used_at DESC, created_at DESC",
        )?;
        let sessions = sessions.query_map(params![account, now() - SESSION], |row| {
            Ok(Session {
                key: row.get(0)?,
                device: row.get(1)?,
                created_at: date(row.get(2)?),
                used_at: date(row.get(3)?),
            })
        })?;
        Ok(sessions.collect::<Result<_, _>>()?)
    }

    /// When the devices of each account were last used. An account without any isn't told.
    pub fn last_seen(&self) -> Result<HashMap<String, Timestamp>> {
        let db = self.db();
        let mut seen = db.prepare(
            "SELECT account, max(used_at) FROM sessions WHERE used_at >= ?1 GROUP BY account",
        )?;
        let seen = seen.query_map([now() - SESSION], |row| {
            Ok((row.get(0)?, date(row.get(1)?)))
        })?;
        Ok(seen.collect::<Result<_, _>>()?)
    }

    pub fn sign_out(&self, account: &str, key: &str) -> Result<()> {
        self.db().execute(
            "DELETE FROM sessions WHERE token = ?2 AND account = ?1",
            [account, key],
        )?;
        Ok(())
    }

    // Settings

    pub fn setting(&self, name: &str) -> Result<Option<String>> {
        let query = "SELECT value FROM settings WHERE name = ?1";
        let value = self.db().query_row(query, [name], |row| row.get(0));
        Ok(value.optional()?)
    }

    /// Keeps a setting, or none
    pub fn set_setting(&self, name: &str, value: Option<&str>) -> Result<()> {
        let db = self.db();
        match value {
            Some(value) => db.execute(
                "INSERT INTO settings (name, value) VALUES (?1, ?2)
                 ON CONFLICT (name) DO UPDATE SET value = excluded.value",
                [name, value],
            )?,
            None => db.execute("DELETE FROM settings WHERE name = ?1", [name])?,
        };
        Ok(())
    }

    // Libraries

    /// Keeps where a library is
    pub fn add_library(&self, id: &str, folder: &str) -> Result<()> {
        self.db().execute(
            "INSERT INTO libraries (id, folder) VALUES (?1, ?2)
             ON CONFLICT (id) DO UPDATE SET folder = excluded.folder",
            [id, folder],
        )?;
        Ok(())
    }

    /// The libraries of an account, and its role in each
    pub fn libraries_of(&self, account: &str) -> Result<Vec<(String, Role)>> {
        let db = self.db();
        let mut roles =
            db.prepare_cached("SELECT library, role FROM members WHERE account = ?1")?;
        let roles = roles.query_map([account], |row| Ok((row.get(0)?, role(row, 1)?)))?;
        Ok(roles.collect::<Result<_, _>>()?)
    }

    pub fn role(&self, library: &str, account: &str) -> Result<Option<Role>> {
        role_of(&self.db(), library, account)
    }

    pub fn members(&self, library: &str) -> Result<Vec<(Account, Role)>> {
        let (db, columns) = (self.db(), Account::COLUMNS);
        let mut members = db.prepare(&format!(
            "SELECT {columns}, m.role FROM members m JOIN accounts a ON a.id = m.account
             WHERE m.library = ?1 ORDER BY a.folded"
        ))?;
        let members =
            members.query_map([library], |row| Ok((Account::read(row)?, role(row, 4)?)))?;
        Ok(members.collect::<Result<_, _>>()?)
    }

    /// Gives a role in a library, or none
    pub fn set_role(&self, library: &str, account: &str, role: Option<Role>) -> Result<()> {
        self.change(|tx| match role {
            Some(role) => join(tx, library, account, role),
            None => {
                tx.execute(
                    "DELETE FROM members WHERE library = ?1 AND account = ?2",
                    [library, account],
                )?;
                Ok(())
            }
        })
    }

    // Links

    /// Makes an invitation, and gives the token of its link
    pub fn invite(&self, by: &str, library: &str, role: Role, guest: &str) -> Result<String> {
        let guest = words(guest);
        match guest.chars().count() {
            0 => return Refusal::told("Enter a name or email for the invitation."),
            count if count > MAX_GUEST => return Refusal::told("This name or email is too long."),
            _ => {}
        }
        let token = secret::token();
        self.change(|tx| {
            forget_old_links(tx)?;
            tx.execute(
                "INSERT INTO links (token, kind, made_by, library, role, expires_at, guest)
                 VALUES (?1, 'invite', ?2, ?3, ?4, ?5, ?6)",
                params![
                    secret::hash(&token),
                    by,
                    library,
                    role.name(),
                    now() + INVITATION,
                    guest,
                ],
            )?;
            Ok(())
        })?;
        Ok(token)
    }

    pub fn invitations(&self, library: &str) -> Result<Vec<Invitation>> {
        let db = self.db();
        let mut links = db.prepare(
            "SELECT token, role, expires_at, guest FROM links
             WHERE kind = 'invite' AND library = ?1 AND expires_at > ?2 ORDER BY expires_at",
        )?;
        let links = links.query_map(params![library, now()], |row| {
            Ok(Invitation {
                key: row.get(0)?,
                role: role(row, 1)?,
                expires_at: date(row.get(2)?),
                guest: row.get(3)?,
            })
        })?;
        Ok(links.collect::<Result<_, _>>()?)
    }

    pub fn cancel_invitation(&self, library: &str, key: &str) -> Result<()> {
        self.db().execute(
            "DELETE FROM links WHERE kind = 'invite' AND library = ?1 AND token = ?2",
            [library, key],
        )?;
        Ok(())
    }

    /// Makes a link that chooses a new password, in place of the one made before. The password
    /// there is still works until then.
    pub fn reset_password(&self, by: Option<&str>, account: &str) -> Result<String> {
        let token = secret::token();
        self.change(|tx| {
            forget_old_links(tx)?;
            tx.execute("DELETE FROM links WHERE account = ?1", [account])?;
            tx.execute(
                "INSERT INTO links (token, kind, made_by, account, expires_at)
                 VALUES (?1, 'password', ?2, ?3, ?4)",
                params![secret::hash(&token), by, account, now() + NEW_PASSWORD],
            )?;
            Ok(())
        })?;
        Ok(token)
    }

    /// What a link gives, if it still does
    pub fn link(&self, token: &str) -> Result<Option<Link>> {
        link_of(&self.db(), &secret::hash(token))
    }

    /// Makes the account of a guest, or gives their role to one there is
    pub fn accept(&self, token: &str, guest: Guest) -> Result<Account> {
        self.change(|tx| {
            let link = take_link(tx, token)?;
            let Link::Invite {
                library,
                role,
                by,
                guest: invited_as,
            } = link
            else {
                return Refusal::told(LINK_OVER);
            };
            let account = match guest {
                Guest::New(new) => {
                    let account = insert(tx, new, false)?;
                    // The name of who invited, which stays when they go
                    tx.execute(
                        "UPDATE accounts SET invited_as = ?2, invited_by = ?3 WHERE id = ?1",
                        params![account.id, invited_as, by],
                    )?;
                    account
                }
                Guest::Known(id) => account_of(tx, id)?
                    .ok_or_else(|| Refusal::Told("This account no longer exists.".into()))?,
            };
            // An invitation never takes anything away
            let had = role_of(tx, &library, &account.id)?;
            join(
                tx,
                &library,
                &account.id,
                had.map_or(role, |had| had.max(role)),
            )?;
            Ok(account)
        })
    }

    /// As whom someone was invited, and by whom
    pub fn invited(&self, account: &str) -> Result<Option<(String, String)>> {
        let invited = "SELECT invited_as, invited_by FROM accounts
             WHERE id = ?1 AND invited_as IS NOT NULL AND invited_by IS NOT NULL";
        let db = self.db();
        let invited = db.query_row(invited, [account], |row| Ok((row.get(0)?, row.get(1)?)));
        Ok(invited.optional()?)
    }

    /// Chooses a password by a link, which signs out all devices
    pub fn choose_password(&self, token: &str, hash: &str) -> Result<Account> {
        self.change(|tx| {
            let Link::Password { account } = take_link(tx, token)? else {
                return Refusal::told(LINK_OVER);
            };
            new_password(tx, &account.id, hash, None)?;
            Ok(account)
        })
    }
}

/// Who accepts an invitation
pub enum Guest<'a> {
    New(&'a NewAccount<'a>),
    /// The id of an account
    Known(&'a str),
}

pub const LINK_OVER: &str = "This link has expired or was already used. Ask for a new one.";

fn insert(tx: &Transaction, new: &NewAccount, admin: bool) -> Result<Account> {
    let name = name(new.name)?;
    let id = secret::id();
    let made = tx.execute(
        "INSERT INTO accounts (id, name, folded, password, admin, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, name, name.to_lowercase(), new.password, admin, now()],
    );
    match made {
        Err(error) if error.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => {
            Refusal::told("This name is already taken.")
        }
        Err(error) => Err(error.into()),
        Ok(_) => Ok(Account {
            id,
            name,
            admin,
            blocked: false,
        }),
    }
}

/// What someone typed, on one line
fn words(typed: &str) -> String {
    typed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name of an account, as it is kept
pub fn name(name: &str) -> Result<String> {
    let name = words(name);
    match name.chars().count() {
        0 => Refusal::told("Enter a name."),
        count if count > MAX_NAME => Refusal::told("This name is too long."),
        _ if name.chars().any(char::is_control) => Refusal::told(
            "This name contains invalid \
                                                                  characters.",
        ),
        _ => Ok(name),
    }
}

/// Whether a password may be chosen
pub fn check_password(password: &str) -> Result<()> {
    if password.chars().count() < MIN_PASSWORD {
        return Refusal::told(format!(
            "Passwords must be at least {MIN_PASSWORD} characters long. Try combining a few words."
        ));
    }
    match password.len() > MAX_PASSWORD {
        true => Refusal::told("This password is too long."),
        false => Ok(()),
    }
}

fn new_password(tx: &Transaction, id: &str, hash: &str, but: Option<&str>) -> Result<()> {
    tx.execute(
        "UPDATE accounts SET password = ?2 WHERE id = ?1",
        [id, hash],
    )?;
    tx.execute(
        "DELETE FROM sessions WHERE account = ?1 AND token IS NOT ?2",
        params![id, but],
    )?;
    tx.execute("DELETE FROM links WHERE account = ?1", [id])?;
    Ok(())
}

fn join(tx: &Transaction, library: &str, account: &str, role: Role) -> Result<()> {
    tx.execute(
        "INSERT INTO members (library, account, role) VALUES (?1, ?2, ?3)
         ON CONFLICT (library, account) DO UPDATE SET role = excluded.role",
        [library, account, role.name()],
    )?;
    Ok(())
}

fn account_of(db: &Connection, id: &str) -> Result<Option<Account>> {
    let columns = Account::COLUMNS;
    let query = format!("SELECT {columns} FROM accounts a WHERE a.id = ?1");
    let account = db.query_row(&query, [id], Account::read);
    Ok(account.optional()?)
}

fn role_of(db: &Connection, library: &str, account: &str) -> Result<Option<Role>> {
    let found = db
        .prepare_cached("SELECT role FROM members WHERE library = ?1 AND account = ?2")?
        .query_row([library, account], |row| role(row, 0));
    Ok(found.optional()?)
}

fn role(row: &Row, column: usize) -> rusqlite::Result<Role> {
    let name: String = row.get(column)?;
    // The table has no other: the least, if it had
    Ok(Role::of(&name).unwrap_or(Role::Reader))
}

/// What a link gives, by the hash of its token. One made by someone who couldn't make it any more
/// gives nothing.
fn link_of(db: &Connection, key: &str) -> Result<Option<Link>> {
    let found = db.query_row(
        "SELECT l.account, l.library, l.role, a.name, l.guest FROM links l
         LEFT JOIN accounts a ON a.id = l.made_by
         LEFT JOIN members m ON m.library = l.library AND m.account = l.made_by
         WHERE l.token = ?1 AND l.expires_at > ?2 AND (
             l.made_by IS NULL
             OR NOT a.blocked AND (a.admin OR l.kind = 'invite' AND m.role IS 'owner')
         )",
        params![key, now()],
        |row| {
            let account: Option<String> = row.get(0)?;
            let library: Option<String> = row.get(1)?;
            let role: Option<String> = row.get(2)?;
            let by: Option<String> = row.get(3)?;
            let guest: Option<String> = row.get(4)?;
            Ok((account, library, role, by, guest))
        },
    );
    Ok(match found.optional()? {
        Some((Some(account), ..)) => {
            account_of(db, &account)?.map(|account| Link::Password { account })
        }
        Some((None, Some(library), Some(role), by, guest)) => {
            Role::of(&role).map(|role| Link::Invite {
                library,
                role,
                by,
                guest,
            })
        }
        _ => None,
    })
}

/// A link works once
fn take_link(tx: &Transaction, token: &str) -> Result<Link> {
    let key = secret::hash(token);
    let link = link_of(tx, &key)?;
    let link = link.ok_or_else(|| Refusal::Told(LINK_OVER.into()))?;
    tx.execute("DELETE FROM links WHERE token = ?1", [key])?;
    Ok(link)
}

fn forget_old_links(tx: &Transaction) -> Result<()> {
    tx.execute("DELETE FROM links WHERE expires_at <= ?1", [now()])?;
    Ok(())
}

/// The file has the hashes of the passwords: for the user of the server alone
#[cfg(unix)]
pub(crate) fn private(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let private = std::fs::Permissions::from_mode(0o600);
    std::fs::set_permissions(path, private).map_err(|error| Refusal::Failed(error.to_string()))
}

#[cfg(not(unix))]
pub(crate) fn private(_: &Path) -> Result<()> {
    Ok(())
}

fn now() -> i64 {
    Timestamp::now().as_millisecond()
}

fn date(milliseconds: i64) -> Timestamp {
    Timestamp::from_millisecond(milliseconds).unwrap_or(Timestamp::UNIX_EPOCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_from_before_the_settings_opens() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
        let accounts = Accounts::with(db).unwrap();
        accounts.set_setting("name", Some("Club")).unwrap();
        assert_eq!(accounts.setting("name").unwrap().as_deref(), Some("Club"));
        accounts.set_setting("name", None).unwrap();
        assert_eq!(accounts.setting("name").unwrap(), None);
    }

    #[test]
    fn an_invitation_from_before_the_guests_still_works() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.execute_batch(SETTINGS).unwrap();
        let link = format!(
            "INSERT INTO accounts VALUES ('anna', 'Anna', 'anna', '', 1, 0, 0);
             INSERT INTO libraries VALUES ('club', 'club');
             INSERT INTO links VALUES ('{}', 'invite', 'anna', NULL, 'club', 'reader', {});",
            secret::hash("old"),
            now() + DAY
        );
        db.execute_batch(&link).unwrap();
        db.pragma_update(None, "user_version", 2).unwrap();
        let accounts = Accounts::with(db).unwrap();
        assert_eq!(accounts.invitations("club").unwrap()[0].guest, None);
        let ben = accounts.accept("old", Guest::New(&new("Ben"))).unwrap();
        assert_eq!(accounts.invited(&ben.id).unwrap(), None);
    }

    #[test]
    fn one_knows_who_was_invited() {
        let (accounts, anna) = accounts();
        let invite = |guest: &str| accounts.invite(&anna.id, "club", Role::Reader, guest);
        assert!(invite(" ").is_err() && invite(&"a".repeat(255)).is_err());
        let link = invite("  Paul of\nthe club ").unwrap();
        let waiting = accounts.invitations("club").unwrap();
        assert_eq!(waiting[0].guest.as_deref(), Some("Paul of the club"));
        let paul = accounts
            .accept(&link, Guest::New(&new("Maverick")))
            .unwrap();
        let invited = Some(("Paul of the club".to_owned(), "Anna".to_owned()));
        assert_eq!(accounts.invited(&paul.id).unwrap(), invited);
        // Another invitation doesn't change where they come from
        let link = invite("Someone").unwrap();
        accounts.accept(&link, Guest::Known(&paul.id)).unwrap();
        assert_eq!(accounts.invited(&paul.id).unwrap(), invited);
        assert_eq!(accounts.invited(&anna.id).unwrap(), None);
    }

    fn accounts() -> (Accounts, Account) {
        let accounts = Accounts::with(Connection::open_in_memory().unwrap()).unwrap();
        accounts.add_library("club", "club").unwrap();
        let anna = accounts.set_up(&new("Anna"), &["club".into()]).unwrap();
        (accounts, anna)
    }

    fn new(name: &str) -> NewAccount<'_> {
        NewAccount { name, password: "" }
    }

    fn guest(accounts: &Accounts, by: &Account, name: &str, role: Role) -> Account {
        let link = accounts.invite(&by.id, "club", role, "A guest").unwrap();
        accounts.accept(&link, Guest::New(&new(name))).unwrap()
    }

    /// Makes all that has a date older
    fn wait(accounts: &Accounts, time: i64) {
        let db = accounts.db();
        db.execute("UPDATE links SET expires_at = expires_at - ?1", [time])
            .unwrap();
        db.execute("UPDATE sessions SET used_at = used_at - ?1", [time])
            .unwrap();
    }

    #[test]
    fn a_server_is_set_up_once() {
        let (accounts, anna) = accounts();
        assert!(anna.admin && !accounts.is_empty().unwrap());
        assert_eq!(accounts.role("club", &anna.id).unwrap(), Some(Role::Owner));
        assert!(accounts.set_up(&new("Eve"), &[]).is_err());
    }

    #[test]
    fn a_link_works_once_and_not_for_long() {
        let (accounts, anna) = accounts();
        let link = accounts
            .invite(&anna.id, "club", Role::Editor, "A guest")
            .unwrap();
        // A name that is taken doesn't use the link up
        let taken = accounts.accept(&link, Guest::New(&new(" ANNA ")));
        assert!(matches!(taken, Err(Refusal::Told(_))));
        let ben = accounts.accept(&link, Guest::New(&new("Ben"))).unwrap();
        assert_eq!(accounts.role("club", &ben.id).unwrap(), Some(Role::Editor));
        assert!(!ben.admin);
        assert!(accounts.accept(&link, Guest::New(&new("Eve"))).is_err());

        let late = accounts
            .invite(&anna.id, "club", Role::Reader, "A guest")
            .unwrap();
        let password = accounts.reset_password(None, &ben.id).unwrap();
        assert_eq!(accounts.invitations("club").unwrap().len(), 1);
        wait(&accounts, NEW_PASSWORD);
        assert!(accounts.choose_password(&password, "x").is_err());
        assert!(accounts.link(&late).unwrap().is_some());
        wait(&accounts, INVITATION);
        assert!(accounts.link(&late).unwrap().is_none());
        assert!(accounts.accept(&late, Guest::New(&new("Eve"))).is_err());

        // One isn't the other
        let password = accounts.reset_password(None, &ben.id).unwrap();
        assert!(accounts.accept(&password, Guest::New(&new("Eve"))).is_err());
        let invite = accounts
            .invite(&anna.id, "club", Role::Reader, "A guest")
            .unwrap();
        assert!(accounts.choose_password(&invite, "x").is_err());
        // Another link for a password takes the place of the first
        let second = accounts.reset_password(None, &ben.id).unwrap();
        assert!(accounts.link(&password).unwrap().is_none());
        assert!(accounts.choose_password(&second, "x").is_ok());
    }

    #[test]
    fn the_links_of_someone_go_with_their_rights() {
        let (accounts, anna) = accounts();
        let ben = guest(&accounts, &anna, "Ben", Role::Owner);
        let link = accounts
            .invite(&ben.id, "club", Role::Owner, "A guest")
            .unwrap();
        accounts
            .set_role("club", &ben.id, Some(Role::Editor))
            .unwrap();
        assert!(accounts.link(&link).unwrap().is_none());
        accounts
            .set_role("club", &ben.id, Some(Role::Owner))
            .unwrap();
        assert!(accounts.link(&link).unwrap().is_some());
        accounts.set_blocked(&ben.id, true).unwrap();
        assert!(accounts.link(&link).unwrap().is_none());
        accounts.set_blocked(&ben.id, false).unwrap();
        accounts.remove(&ben.id).unwrap();
        assert!(accounts.link(&link).unwrap().is_none());
    }

    #[test]
    fn an_invitation_takes_nothing_away() {
        let (accounts, anna) = accounts();
        let ben = guest(&accounts, &anna, "Ben", Role::Editor);
        for (invited, then) in [(Role::Reader, Role::Editor), (Role::Owner, Role::Owner)] {
            let link = accounts
                .invite(&anna.id, "club", invited, "A guest")
                .unwrap();
            accounts.accept(&link, Guest::Known(&ben.id)).unwrap();
            assert_eq!(accounts.role("club", &ben.id).unwrap(), Some(then));
        }
    }

    #[test]
    fn there_is_always_an_administrator() {
        let (accounts, anna) = accounts();
        let ben = guest(&accounts, &anna, "Ben", Role::Reader);
        assert!(accounts.set_admin(&anna.id, false).is_err());
        assert!(accounts.set_blocked(&anna.id, true).is_err());
        assert!(accounts.remove(&anna.id).is_err());
        // Someone blocked manages nothing
        accounts.set_admin(&ben.id, true).unwrap();
        accounts.set_blocked(&ben.id, true).unwrap();
        assert!(accounts.remove(&anna.id).is_err());
        accounts.set_blocked(&ben.id, false).unwrap();
        accounts.remove(&anna.id).unwrap();
        assert_eq!(accounts.all().unwrap().len(), 1);
    }

    #[test]
    fn a_device_is_signed_out_by_all_that_must() {
        let (accounts, anna) = accounts();
        let ben = guest(&accounts, &anna, "Ben", Role::Reader);
        let signed_in = |token: &str| accounts.of_token(token).unwrap().map(|(a, _)| a.name);
        let phone = accounts.sign_in(&ben.id, "Phone").unwrap();
        let laptop = accounts.sign_in(&ben.id, "Laptop").unwrap();
        assert_eq!(signed_in(&phone).as_deref(), Some("Ben"));
        // The token itself isn't kept
        let sessions = accounts.sessions(&ben.id).unwrap();
        assert!(sessions.len() == 2 && sessions.iter().all(|one| one.key != phone));
        // Nobody signs out another
        let (_, key) = accounts.of_token(&phone).unwrap().unwrap();
        accounts.sign_out(&anna.id, &key).unwrap();
        assert!(signed_in(&phone).is_some());

        accounts.set_password(&ben.id, "x", Some(&key)).unwrap();
        assert!(signed_in(&phone).is_some() && signed_in(&laptop).is_none());
        // Used from time to time, for as long as one likes
        for _ in 0..3 {
            wait(&accounts, SESSION - DAY);
            assert!(signed_in(&phone).is_some());
        }
        wait(&accounts, SESSION + DAY);
        assert!(signed_in(&phone).is_none());

        let phone = accounts.sign_in(&ben.id, "").unwrap();
        accounts.set_blocked(&ben.id, true).unwrap();
        assert!(signed_in(&phone).is_none() && accounts.sign_in(&ben.id, "").is_err());
        accounts.set_blocked(&ben.id, false).unwrap();
        assert!(signed_in(&phone).is_none());
        let phone = accounts.sign_in(&ben.id, "").unwrap();
        accounts.remove(&ben.id).unwrap();
        assert!(signed_in(&phone).is_none());
    }
}
