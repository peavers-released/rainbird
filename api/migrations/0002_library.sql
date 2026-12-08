-- The program library: any number of programs. Those in the schedule
-- (`enabled`) water; the planner (planner.rs) loads them into the
-- controller's three slots ahead of their starts and takes them out after.

ALTER TABLE programs ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1));
ALTER TABLE programs ADD COLUMN created_at INTEGER NOT NULL DEFAULT 0;

-- Every program has a name of its own now. One that had none takes the
-- letter of its slot; two that shared one are told apart by number.
UPDATE programs
SET name = 'Program ' || (SELECT slot FROM slots WHERE slots.program_id = programs.id)
WHERE name IS NULL AND id IN (SELECT program_id FROM slots WHERE program_id IS NOT NULL);
UPDATE programs SET name = 'Program ' || id WHERE name IS NULL OR trim(name) = '';
UPDATE programs
SET name = name || ' ' || id
WHERE EXISTS (
    SELECT 1 FROM programs other
    WHERE other.name = programs.name COLLATE NOCASE AND other.id < programs.id
);
CREATE UNIQUE INDEX programs_name ON programs (name COLLATE NOCASE);

-- A saved schedule is a set of programs: applying it puts those in the
-- schedule and takes the rest out. `profiles.programs` keeps what one held
-- before, by slot letter, until db.rs (`upgrade_profiles`) turns it into a
-- set; after that it is '{}'.
CREATE TABLE profile_programs (
    profile_id INTEGER NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    program_id INTEGER NOT NULL REFERENCES programs (id) ON DELETE CASCADE,
    PRIMARY KEY (profile_id, program_id)
);

-- The controller keeps local time. Its clock as seconds ahead of UTC, read
-- at `clock_at`, so the planner and the pages know the controller's time
-- without asking it.
ALTER TABLE controller ADD COLUMN clock_offset INTEGER;
ALTER TABLE controller ADD COLUMN clock_at INTEGER;
