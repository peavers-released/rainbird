-- The app's own store. The web app and agents read and change what is here;
-- a worker (worker.rs) makes the controller match it in the background.
-- Times are Unix seconds. Programs are kept in the form set_program takes
-- (schedule.rs, ProgramChange), as JSON.

-- How to reach the controller, which water restrictions to follow, and
-- whether the controller should obey its rain sensor. One row. A value the
-- environment sets wins over this one (settings.rs). It holds the PIN, which
-- is why the database file is readable by its owner only.
CREATE TABLE settings (
    id                   INTEGER PRIMARY KEY CHECK (id = 1),
    host                 TEXT,
    pin                  TEXT,
    scheme               TEXT CHECK (scheme IN ('https', 'http')),
    restrictions         TEXT,
    -- 1 obeys the sensor, 0 bypasses it, null leaves it as the controller has it.
    rain_sensor          INTEGER CHECK (rain_sensor IN (0, 1)),
    rain_sensor_revision INTEGER NOT NULL DEFAULT 0
);
INSERT INTO settings (id) VALUES (1);

CREATE TABLE zone_names (
    zone INTEGER PRIMARY KEY CHECK (zone BETWEEN 1 AND 32),
    name TEXT NOT NULL
);

-- Programs. `change` is null until the program is read from the controller
-- for the first time. `revision` is the store's revision of its last change.
CREATE TABLE programs (
    id         INTEGER PRIMARY KEY,
    name       TEXT,
    change     TEXT,
    revision   INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0
);

-- The controller's three program slots and the program each holds.
CREATE TABLE slots (
    slot       TEXT PRIMARY KEY CHECK (slot IN ('A', 'B', 'C')),
    program_id INTEGER REFERENCES programs (id) ON DELETE SET NULL,
    revision   INTEGER NOT NULL DEFAULT 0
);
INSERT INTO programs (id) VALUES (1), (2), (3);
INSERT INTO slots (slot, program_id) VALUES ('A', 1), ('B', 2), ('C', 3);

-- How far the controller has caught up. Every change to what it should hold
-- takes the next revision; the worker records the revision it last wrote.
-- One row.
CREATE TABLE sync (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    revision        INTEGER NOT NULL DEFAULT 0,
    synced_revision INTEGER NOT NULL DEFAULT 0,
    -- When the oldest change the controller does not have yet was made.
    pending_since   INTEGER,
    synced_at       INTEGER,
    attempted_at    INTEGER,
    -- Why the last attempt failed; null once one works.
    error           TEXT
);
INSERT INTO sync (id) VALUES (1);

-- The controller as last read. One row, empty until it answers.
CREATE TABLE controller (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    model_id            TEXT,
    protocol            TEXT,
    -- JSON arrays of zone numbers.
    wired               TEXT,
    running             TEXT,
    rain_sensor_active  INTEGER,
    rain_sensor_enabled INTEGER,
    rain_delay_days     INTEGER,
    read_at             INTEGER,
    -- The schedule pages as last read or written (hex, schedule.rs), to
    -- tell when someone changes them at the controller.
    pages               TEXT,
    pages_at            INTEGER
);
INSERT INTO controller (id) VALUES (1);

-- Saved schedules: all three programs, by slot letter, as JSON.
CREATE TABLE profiles (
    id       INTEGER PRIMARY KEY,
    name     TEXT NOT NULL UNIQUE COLLATE NOCASE,
    saved_at INTEGER NOT NULL,
    programs TEXT NOT NULL
);

-- Every reading of the water utility's stage.
CREATE TABLE restriction_checks (
    id             INTEGER PRIMARY KEY,
    checked_at     INTEGER NOT NULL,
    stage          INTEGER,
    since          TEXT,
    upcoming_stage INTEGER,
    upcoming_from  TEXT,
    profile        TEXT,
    problem        TEXT
);

-- The profile last applied for the restrictions. One row at most.
CREATE TABLE restriction_applied (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    profile TEXT NOT NULL,
    stage   INTEGER NOT NULL,
    at      INTEGER NOT NULL
);

-- What happened, newest last: watering started and stopped, schedule
-- changes sent to the controller, changes found made at the controller.
CREATE TABLE events (
    id          INTEGER PRIMARY KEY,
    at          INTEGER NOT NULL,
    kind        TEXT NOT NULL,
    detail      TEXT NOT NULL DEFAULT '{}',
    resolved_at INTEGER
);
CREATE INDEX events_kind_at ON events (kind, at);

-- Files from before the database, once copied in.
CREATE TABLE imported (
    file TEXT PRIMARY KEY,
    at   INTEGER NOT NULL
);
