-- What the user wrote, or can't be found again. Dates are in milliseconds since 1970.

CREATE TABLE library (
    one          INTEGER PRIMARY KEY CHECK (one = 1),
    id           TEXT    NOT NULL,     -- random, made with the library
    name         TEXT    NOT NULL,
    revision     INTEGER NOT NULL,     -- one more at each change: tells clients to ask again
    opened_by    TEXT                  -- the computer that has it open, null once closed
);

CREATE TABLE flights (
    key          INTEGER PRIMARY KEY,
    id           TEXT    NOT NULL UNIQUE, -- SHA-256 of the log, or the service's own id in a remote
    sha256       TEXT,                 -- of the log, when known
    added_at     INTEGER,
    added_by     TEXT,                 -- the name of who did, in a library on a server
    owner        TEXT,                 -- and the id of their account there
    deleted_at   INTEGER,              -- in the trash since
    name         TEXT,
    notes        TEXT,
    color        TEXT,
    keychains    TEXT,                 -- JSON
    copied_from  TEXT,                 -- library, flight and date, JSON: for people to read
    manual       TEXT                  -- in place of what its log doesn't tell, JSON: start, utc_offset
);

CREATE TABLE tags (
    flight       INTEGER NOT NULL REFERENCES flights (key) ON DELETE CASCADE,
    tag          TEXT    NOT NULL,
    PRIMARY KEY (tag, flight)
) WITHOUT ROWID;
CREATE INDEX tags_flight ON tags (flight);

CREATE TABLE equipment (
    kind         TEXT    NOT NULL,     -- aircraft, battery
    serial       TEXT    NOT NULL,
    name         TEXT,
    text         TEXT    NOT NULL,     -- its name as it is searched
    PRIMARY KEY (kind, serial)
) WITHOUT ROWID;

CREATE TABLE maintenance (
    key          INTEGER PRIMARY KEY,
    kind         TEXT    NOT NULL,
    serial       TEXT    NOT NULL,
    at           INTEGER NOT NULL,
    comment      TEXT    NOT NULL
);

-- What comes from the logs, and can be made again

CREATE TABLE files (
    path         TEXT    PRIMARY KEY,  -- in the library's folder
    flight       INTEGER NOT NULL REFERENCES flights (key) ON DELETE CASCADE,
    form         TEXT    NOT NULL,     -- log, refly
    size         INTEGER NOT NULL,
    sha256       TEXT    NOT NULL,     -- of the bytes of this file
    UNIQUE (flight, form)
);

CREATE TABLE readings (
    flight       INTEGER PRIMARY KEY REFERENCES flights (key) ON DELETE CASCADE,
    importer     INTEGER NOT NULL,     -- revision that read it: read again when ours is newer
    state        TEXT    NOT NULL,     -- ready, waiting (for keychains), failed
    error        TEXT,
    start        INTEGER,
    utc_offset   INTEGER,              -- seconds the local time is ahead of UTC
    duration     REAL,                 -- seconds: the length of the log
    air_time     REAL,                 -- seconds in the air
    distance     REAL,                 -- meters, as the two below
    max_distance REAL,
    max_height   REAL,
    max_speed    REAL,                 -- meters per second
    photos       INTEGER,
    videos       INTEGER,
    warnings     INTEGER,
    latitude     REAL,                 -- of the takeoff
    longitude    REAL,
    place        TEXT,
    model        TEXT,
    serial       TEXT,
    text         TEXT    NOT NULL DEFAULT '', -- name, notes, tags, place, model: lower case, no accents
    same_as      INTEGER REFERENCES flights (key) ON DELETE SET NULL -- another log of the same flight, shown instead
);
CREATE INDEX readings_start ON readings (start);
CREATE INDEX readings_serial ON readings (serial, start);
CREATE INDEX readings_same_as ON readings (same_as);

CREATE TABLE batteries (
    flight       INTEGER NOT NULL REFERENCES flights (key) ON DELETE CASCADE,
    slot         INTEGER NOT NULL,
    serial       TEXT,
    cycles       INTEGER,
    PRIMARY KEY (flight, slot)
) WITHOUT ROWID;
CREATE INDEX batteries_serial ON batteries (serial);

-- The small track of the list and of the map: 64 points at most, an encoded polyline to 5 decimals.
-- Apart, as the details below, to keep the readings light
CREATE TABLE tracks (
    flight       INTEGER PRIMARY KEY REFERENCES flights (key) ON DELETE CASCADE,
    points       TEXT    NOT NULL
);

-- Metadata and summary
CREATE TABLE details (
    flight       INTEGER PRIMARY KEY REFERENCES flights (key) ON DELETE CASCADE,
    detail       TEXT    NOT NULL      -- JSON
);
