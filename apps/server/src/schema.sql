CREATE TABLE accounts (
    id           TEXT    PRIMARY KEY,  -- random: `flights.owner` in the libraries
    name         TEXT    NOT NULL UNIQUE,
    folded       TEXT    NOT NULL UNIQUE,  -- the name in lower case: two that look alike are one
    password     TEXT    NOT NULL,     -- Argon2id
    admin        INTEGER NOT NULL DEFAULT 0,
    blocked      INTEGER NOT NULL DEFAULT 0,
    created_at   INTEGER NOT NULL
);

CREATE TABLE libraries (
    id           TEXT    PRIMARY KEY,
    folder       TEXT    NOT NULL      -- under `libraries/`, as it was found last
);

CREATE TABLE members (
    library      TEXT    NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    account      TEXT    NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    role         TEXT    NOT NULL CHECK (role IN ('reader', 'contributor', 'editor', 'owner')),
    PRIMARY KEY (library, account)
) WITHOUT ROWID;

CREATE TABLE sessions (
    token        TEXT    PRIMARY KEY,  -- hashed
    account      TEXT    NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    device       TEXT    NOT NULL,     -- as shown to its user
    created_at   INTEGER NOT NULL,
    used_at      INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE links (
    token        TEXT    PRIMARY KEY,  -- hashed
    kind         TEXT    NOT NULL CHECK (kind IN ('invite', 'password')),
    made_by      TEXT    REFERENCES accounts (id) ON DELETE CASCADE,  -- none: the command line
    account      TEXT    REFERENCES accounts (id) ON DELETE CASCADE,  -- whose new password
    library      TEXT    REFERENCES libraries (id) ON DELETE CASCADE, -- invited to
    role         TEXT,
    expires_at   INTEGER NOT NULL
) WITHOUT ROWID;
