//! What the user changes: names, notes, colors, dates, tags, the trash and the names of the equipment.

use std::collections::BTreeSet;

use jiff::fmt::temporal::Pieces;
use jiff::Timestamp;
use rusqlite::{params, Connection, OptionalExtension};

use super::text::fold;
use super::{key_of, kind_name, list, now, same, sql, Result, StoredLibrary};
use crate::{Edit, EquipmentKind, LibraryError};

impl StoredLibrary {
    pub(super) fn edit_flights(&self, ids: &[String], edit: &Edit) -> Result<()> {
        let can = self.actor.can;
        if !can.edit && !can.edit_own {
            return Err(LibraryError::Forbidden);
        }
        let color = edit.set.color.as_deref().map(color).transpose()?;
        let start = edit.set.start.as_deref().map(start).transpose()?;
        let add = super::tags(&edit.tags.add);
        let remove = super::tags(&edit.tags.remove);
        self.change(|tx| {
            for key in self.keys(tx, ids, can.edit)? {
                let set = |column: &str, value: Option<&str>| {
                    let value = value.filter(|value| !value.is_empty());
                    tx.prepare_cached(&format!("UPDATE flights SET {column} = ?2 WHERE key = ?1"))
                        .and_then(|mut set| set.execute(params![key, value]))
                        .map_err(sql)
                };
                if let Some(was) = &edit.was {
                    let notes = "SELECT coalesce(notes, '') FROM flights WHERE key = ?1";
                    let notes: String = tx
                        .query_row(notes, [key], |row| row.get(0))
                        .map_err(sql)?;
                    // Those of the change itself: it was sent twice
                    let again = edit.set.notes.as_deref() == Some(&notes);
                    if notes != was.notes && !again {
                        return Err(LibraryError::Conflict { notes });
                    }
                }
                if let Some(name) = &edit.set.name {
                    set("name", Some(name.trim()))?;
                }
                if let Some(notes) = &edit.set.notes {
                    set("notes", Some(notes))?;
                }
                if let Some(color) = &color {
                    set("color", color.as_deref())?;
                }
                if let Some(start) = start {
                    set_start(tx, key, start)?;
                }
                tx.prepare_cached(
                    "DELETE FROM tags WHERE flight = ?1 AND tag IN (SELECT value FROM json_each(?2))",
                )
                .and_then(|mut tags| tags.execute(params![key, list(&remove)]))
                .map_err(sql)?;
                add_tags(tx, key, &add)?;
                write_text(tx, key)?;
                same::choose(tx, key)?;
            }
            Ok(())
        })
    }

    pub(super) fn delete_flights(&self, ids: &[String]) -> Result<()> {
        let can = self.actor.can;
        if !can.delete && !can.delete_own {
            return Err(LibraryError::Forbidden);
        }
        self.change(|tx| {
            for key in self.keys(tx, ids, can.delete)? {
                // Deleted already: since then
                tx.execute(
                    "UPDATE flights SET deleted_at = coalesce(deleted_at, ?2) WHERE key = ?1",
                    params![key, now()],
                )
                .map_err(sql)?;
                show_alone(tx, key)?;
                same::choose(tx, key)?;
            }
            Ok(())
        })
    }

    pub(super) async fn restore_flights(&self, ids: &[String]) -> Result<()> {
        let can = self.actor.can;
        if !can.delete && !can.delete_own {
            return Err(LibraryError::Forbidden);
        }
        // Not while their files are being erased
        let _files = self.shared.files.lock().await;
        self.change(|tx| {
            for key in self.keys(tx, ids, can.delete)? {
                restore(tx, key)?;
            }
            Ok(())
        })
    }

    pub(super) async fn purge_flights(&self, ids: &[String]) -> Result<()> {
        if !self.actor.can.purge {
            return Err(LibraryError::Forbidden);
        }
        let _files = self.shared.files.lock().await;
        let ids: BTreeSet<&String> = ids.iter().collect();
        let mut trash = Vec::new();
        {
            let db = self.db();
            for id in ids {
                let flight = "SELECT key, deleted_at IS NOT NULL FROM flights WHERE id = ?1";
                let flight = db.query_row(flight, [id], |row| Ok((row.get(0)?, row.get(1)?)));
                match flight.optional().map_err(sql)? {
                    Some((key, true)) => trash.push((key, super::list::files(&db, key)?)),
                    // Someone took it out of the trash
                    Some((_, false)) => return Err(LibraryError::NotFound(id.clone())),
                    None => {}
                }
            }
        }
        // The files first: should it stop between the two, the flight is still there to be erased
        // again, where a log left alone would be seen by nobody
        for (key, files) in trash {
            for file in files {
                self.folder().remove(&file.path).await?;
            }
            self.change(|tx| {
                tx.execute("DELETE FROM flights WHERE key = ?1", params![key])
                    .map_err(sql)
            })?;
        }
        Ok(())
    }

    pub(super) fn name_one(
        &self,
        kind: EquipmentKind,
        serial: &str,
        name: Option<&str>,
    ) -> Result<()> {
        if !self.actor.can.edit {
            return Err(LibraryError::Forbidden);
        }
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        self.change(|tx| {
            let changed = match name {
                Some(name) => tx.execute(
                    "INSERT INTO equipment (kind, serial, name, text) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT DO UPDATE SET name = excluded.name, text = excluded.text",
                    params![kind_name(kind), serial, name, fold(name)],
                ),
                None => tx.execute(
                    "DELETE FROM equipment WHERE kind = ?1 AND serial = ?2",
                    params![kind_name(kind), serial],
                ),
            };
            changed.map_err(sql).map(|_| ())
        })
    }

    /// The keys of flights, each once: all must be there, and be the user's own unless they may
    /// change those of anyone
    fn keys(&self, db: &Connection, ids: &[String], of_anyone: bool) -> Result<BTreeSet<i64>> {
        let mut keys = BTreeSet::new();
        for id in ids {
            let key = key_of(db, id)?;
            if !of_anyone {
                let owner = "SELECT owner FROM flights WHERE key = ?1";
                let owner = db.query_row(owner, [key], |row| row.get::<_, Option<String>>(0));
                if owner.map_err(sql)?.as_deref() != self.user() {
                    return Err(LibraryError::Forbidden);
                }
            }
            keys.insert(key);
        }
        Ok(keys)
    }
}

/// Takes a flight out of the trash
pub(super) fn restore(db: &Connection, key: i64) -> Result<()> {
    db.execute("UPDATE flights SET deleted_at = NULL WHERE key = ?1", [key])
        .map_err(sql)?;
    same::choose(db, key)
}

/// No longer hidden behind another log
fn show_alone(db: &Connection, key: i64) -> Result<()> {
    db.execute(
        "UPDATE readings SET same_as = NULL WHERE flight = ?1",
        [key],
    )
    .map_err(sql)
    .map(|_| ())
}

pub(super) fn add_tags(db: &Connection, key: i64, tags: &[String]) -> Result<()> {
    db.prepare_cached(
        "INSERT OR IGNORE INTO tags (flight, tag) SELECT ?1, value FROM json_each(?2)",
    )
    .and_then(|mut add| add.execute(params![key, list(tags)]))
    .map_err(sql)
    .map(|_| ())
}

/// Milliseconds since 1970, and the seconds the local time is ahead of UTC
type Start = (i64, i32);

/// A start as it is kept, none for an empty one
fn start(text: &str) -> Result<Option<Start>> {
    if text.is_empty() {
        return Ok(None);
    }
    let read = || {
        let at: Timestamp = text.parse().ok()?;
        let offset = Pieces::parse(text).ok()?.to_numeric_offset();
        let offset = offset.map_or(0, |offset| offset.seconds());
        Some((at.as_millisecond(), offset))
    };
    let start = read().ok_or_else(|| LibraryError::Other(format!("{text} isn't a date")))?;
    Ok(Some(start))
}

/// Writes the start of a flight whose log tells none
fn set_start(db: &Connection, key: i64, start: Option<Start>) -> Result<()> {
    let told = "SELECT EXISTS (SELECT 1 FROM details
                WHERE flight = ?1 AND json_extract(detail, '$.summary.start') IS NOT NULL)";
    if db.query_row(told, [key], |row| row.get(0)).map_err(sql)? {
        return Ok(());
    }
    let before = same::Moment::of(db, key)?;
    show_alone(db, key)?;
    let manual = match start {
        Some((at, offset)) => db.execute(
            "UPDATE flights SET manual = json_set(coalesce(manual, '{}'),
                 '$.start', ?2, '$.utc_offset', ?3) WHERE key = ?1",
            params![key, at, offset],
        ),
        None => db.execute(
            "UPDATE flights SET manual =
                 nullif(json_remove(manual, '$.start', '$.utc_offset'), '{}') WHERE key = ?1",
            [key],
        ),
    };
    manual.map_err(sql)?;
    db.execute(
        "UPDATE readings SET start = NULL, utc_offset = (SELECT
             json_extract(detail, '$.meta.utc_offset') FROM details WHERE flight = ?1)
         WHERE flight = ?1",
        [key],
    )
    .map_err(sql)?;
    write_start(db, key)?;
    match before {
        Some(before) => before.choose(db),
        None => Ok(()),
    }
}

/// Puts the start that the user wrote where the log told none
pub(super) fn write_start(db: &Connection, key: i64) -> Result<()> {
    db.prepare_cached(
        "UPDATE readings SET start = json_extract(f.manual, '$.start'),
             utc_offset = json_extract(f.manual, '$.utc_offset')
         FROM flights f WHERE f.key = readings.flight AND readings.flight = ?1
             AND readings.start IS NULL AND json_extract(f.manual, '$.start') IS NOT NULL",
    )
    .and_then(|mut start| start.execute([key]))
    .map_err(sql)
    .map(|_| ())
}

/// Writes again what is searched of a flight, after any change of it
pub(super) fn write_text(db: &Connection, key: i64) -> Result<()> {
    db.prepare_cached(
        "UPDATE readings SET text = (
             SELECT fold(concat_ws(char(10), f.name, f.notes,
                 (SELECT group_concat(tag, char(10)) FROM tags WHERE flight = f.key),
                 readings.place, readings.model))
             FROM flights f WHERE f.key = readings.flight)
         WHERE flight = ?1",
    )
    .and_then(|mut text| text.execute([key]))
    .map_err(sql)
    .map(|_| ())
}

/// A color as it is kept, none for an empty one: whoever reads it draws with it as it is
pub(super) fn color(color: &str) -> Result<Option<String>> {
    if color.is_empty() {
        return Ok(None);
    }
    let digits = color.strip_prefix('#');
    let valid = digits.is_some_and(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()));
    match valid {
        true => Ok(Some(color.to_ascii_lowercase())),
        false => Err(LibraryError::Other(format!("{color} isn't a color"))),
    }
}
