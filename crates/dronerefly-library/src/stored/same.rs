//! Two logs of one flight, as the phone's and the aircraft's: only one is shown.

use rusqlite::{params, Connection, OptionalExtension};

use super::{rows, sql, Result};

/// Milliseconds between the starts of two logs of one flight
const APART: i64 = 2000;

/// What tells the flights that may be the same: the aircraft, and when they started
pub struct Moment {
    serial: String,
    start: i64,
}

impl Moment {
    /// None when the log doesn't tell both: nothing is concluded
    pub fn of(db: &Connection, key: i64) -> Result<Option<Moment>> {
        db.prepare_cached(
            "SELECT serial, start FROM readings
             WHERE flight = ?1 AND serial IS NOT NULL AND start IS NOT NULL",
        )
        .and_then(|mut moment| {
            let moment = moment.query_row([key], |row| {
                Ok(Moment {
                    serial: row.get(0)?,
                    start: row.get(1)?,
                })
            });
            moment.optional()
        })
        .map_err(sql)
    }

    /// Chooses the log shown among those of this moment. One with something the user wrote is
    /// always shown, so that nothing written is ever hidden; else the longest is.
    pub fn choose(&self, db: &Connection) -> Result<()> {
        let logs: Vec<(i64, bool)> = rows(
            db,
            "SELECT f.key,
                f.name IS NOT NULL OR f.notes IS NOT NULL OR f.color IS NOT NULL
                    OR f.manual IS NOT NULL
                    OR EXISTS (SELECT 1 FROM tags WHERE flight = f.key) AS written
             FROM readings r JOIN flights f ON f.key = r.flight
             WHERE r.serial = ?1 AND r.start BETWEEN ?2 AND ?3 AND f.deleted_at IS NULL
             ORDER BY written DESC, r.duration DESC, f.key",
            params![self.serial, self.start - APART, self.start + APART],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let Some((shown, _)) = logs.first() else {
            return Ok(());
        };
        let mut hide = db
            .prepare_cached("UPDATE readings SET same_as = ?2 WHERE flight = ?1")
            .map_err(sql)?;
        for (key, written) in &logs {
            let same_as = (key != shown && !written).then_some(shown);
            hide.execute(params![key, same_as]).map_err(sql)?;
        }
        Ok(())
    }
}

/// Chooses again the log shown among those of the same flight as this one, after a change of it
pub fn choose(db: &Connection, key: i64) -> Result<()> {
    match Moment::of(db, key)? {
        Some(moment) => moment.choose(db),
        None => Ok(()),
    }
}
